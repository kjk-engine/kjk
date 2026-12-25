//! Character Preview & Modular Equipment Mannequin Mode for `kjk-studio`,
//! backed by ultra-fast 3-tier live asset hot-reload:
//!
//! - **Tier 0 (`models/*.toml`):** reloads eyelid/speech sidecar config in `< 2 ms`.
//! - **Tier 1 (existing `.tpc`/`.tga` edit):** decodes ONLY the changed image(s)
//!   and swaps GPU handles in place via `SharedImages::replace_variants` while
//!   bypassing `SceneContent` change detection (`~10–35 ms`, even for 4K maps).
//! - **Tier 2 (`.mdl`/`.mdx`, new companion map, `.txi`, `.2da`, equipment swap):**
//!   remounts ONLY loose mod layers (`< 1 ms`), evicts changed paths via
//!   `viewer::forget`, loads ONLY the character + missing/dirty textures via
//!   `viewer::textures_incremental` (zero memcpy / zero GPU re-upload for
//!   unchanged 4K maps), and respawns ONLY the character entities under
//!   `SceneRoot` while leaving the neutral stage or real KOTOR module intact!

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use asset_odyssey::model::{IDENTITY, LightIr, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy_egui::egui;
use fmt_odyssey::ResType;
use game_render::render_hub::Hub;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub, SpawnModels};
use kjk_game::scene::{Animator, LiveBlades, SceneContent, SceneModel, SceneRoot, game_to_bevy};
use kjk_game::viewer::{
    CharacterPreviewSpec, CreatureLoad, HeadRigid, LoadedScene, Placed, ResolverSource,
};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::anim_catalog::{
    self, ActionReelState, AnimCategory, ClipMeta, ClipSource, JaRigContext, ReelPreset,
};
use crate::light_sets::{self, Lamp, LightSet};
use crate::state::EditorState;
use crate::theme;
use crate::watch::{AssetWatcher, WatchChange};

/// Canonical base mannequin presets (`--mannequin female|male`).
///
/// Both K1 and TSL share the same medium player `appearance.2da` rows
/// (`122` = `P_FEM_C_MED_01` / `pfbam` + `pfhc01`,
/// `167` = `P_MAL_C_MED_01` / `pmbam` + `pmhc01`), resolved from whichever
/// game (`k1` or `tsl`) Studio was launched with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MannequinPreset {
    Female,
    Male,
}

impl MannequinPreset {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "female" | "f" | "k1_female" | "k1-female" | "female_k1" | "tsl_female"
            | "tsl-female" | "k2_female" | "female_tsl" => Some(Self::Female),
            "male" | "m" | "k1_male" | "k1-male" | "male_k1" | "tsl_male" | "tsl-male"
            | "k2_male" | "male_tsl" => Some(Self::Male),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Female => "female",
            Self::Male => "male",
        }
    }

    pub(crate) fn apply_to(self, spec: &mut CharacterPreviewSpec) {
        spec.body = None;
        spec.body_tex = None;
        spec.head_tex = None;
        spec.armor = None;
        match self {
            // Both K1 and TSL `appearance.2da` share the same medium player
            // mannequin rows:
            //   122 = `P_FEM_C_MED_01` (`PFBAM` / head 36 = `pfhc01`)
            //   167 = `P_MAL_C_MED_01` (`PMBAM` / head 51 = `pmhc01`)
            Self::Female => {
                spec.appearance = Some(122);
                spec.head = Some("pfhc01".to_string());
            }
            Self::Male => {
                spec.appearance = Some(167);
                spec.head = Some("pmhc01".to_string());
            }
        }
    }
}

/// Shows the woman or the man of the mounted character mod, or the game's own
/// mannequin when there is none.
pub(crate) fn show_mannequin(cs: &mut CharacterState, preset: MannequinPreset) -> String {
    let own = cs.mpfb.live.mhr_instant_mode
        || (cs.mounted_mods.iter())
            .any(|m| m.join("mhr_manifest.json").is_file() || m.join("mpfb_morphs").is_dir());
    if own {
        cs.spec.body = None;
        cs.spec.body_tex = None;
        cs.spec.head = None;
        cs.spec.head_tex = None;
        cs.spec.armor = None;
        cs.spec.appearance = Some(match preset {
            MannequinPreset::Female => 4,
            MannequinPreset::Male => 6,
        });
    } else {
        preset.apply_to(&mut cs.spec);
    }
    cs.mpfb.active_female = matches!(preset, MannequinPreset::Female);
    cs.mpfb.live.live_morph_dirty = true;
    cs.ask_reload(PendingAction::CharacterOnly);
    format!("mannequin {}", preset.label())
}

/// Portrait vertical field of view in degrees (~85 mm full-frame equivalent)
/// eliminating wide-angle nose/eye distortion during character look-dev.
pub(crate) const PORTRAIT_FOV_DEG: f32 = 26.0;

/// Active diagnostic visualization mode (Phase 4 + Phase 1 shader look-dev).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum DebugMode {
    #[default]
    Off,
    Wireframe,
    Bones,
    Dangly,
    Capsules,
    Channel(String),
    Shader(u32, &'static str),
}

impl DebugMode {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Off => "off".into(),
            Self::Wireframe => "wireframe".into(),
            Self::Bones => "bones".into(),
            Self::Dangly => "dangly".into(),
            Self::Capsules => "capsules".into(),
            Self::Channel(ch) => format!("channel:{ch}"),
            Self::Shader(_, name) => format!("shader:{name}"),
        }
    }
}

/// Live mesh/skeleton/dangly statistics reported in the HUD and `live.json`.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub(crate) struct CharacterStats {
    pub(crate) meshes: usize,
    pub(crate) triangles: usize,
    pub(crate) vertices: usize,
    pub(crate) bones: usize,
    pub(crate) dangly_meshes: usize,
    pub(crate) dangly_vertices: usize,
    pub(crate) textures: usize,
    pub(crate) texture_bytes: usize,
    pub(crate) lod: String,
    pub(crate) body_model: String,
    pub(crate) head_model: Option<String>,
}

/// Stateful 3-angle triptych capture (`yaw+0°`, `yaw+35°`, `yaw+90°`).
/// Keeps `CharacterState::is_busy() == true` until all 3 panels are written to
/// disk (`pictures.outcome`), stitched into `out_path` (`W x H`), and the
/// camera pose is restored.
#[derive(Debug, Clone)]
pub(crate) struct TriptychCapture {
    pub(crate) out_path: PathBuf,
    pub(crate) final_size: (u32, u32),
    pub(crate) panel_size: (u32, u32),
    pub(crate) panel_paths: [PathBuf; 3],
    pub(crate) saved_target: [f32; 3],
    pub(crate) saved_distance: f32,
    pub(crate) saved_yaw_deg: f32,
    pub(crate) saved_pitch_deg: f32,
    pub(crate) step: usize,
    pub(crate) pending_ticket: Option<u64>,
}

/// Active speech preview state (Phase 3 `.lip` + `.wav` + coarticulation).
pub(crate) struct SpeechPreview {
    pub(crate) vo_resref: String,
    pub(crate) lip: fmt_odyssey::lip::Lip,
    pub(crate) envelope: Option<kjk_game::speech::Envelope>,
    /// The line's own performance, which a face with a face file shows
    /// instead of the lip file.
    pub(crate) take: Option<std::sync::Arc<kjk_game::face_rig::Take>>,
    pub(crate) time: f32,
    pub(crate) playing: bool,
    pub(crate) coarticulation: bool,
    pub(crate) talk_animator: Option<Animator>,
    pub(crate) rig: Option<kjk_game::speech::Rig>,
}

/// Active root-motion physics test impulse (Phase 3).
#[derive(Debug, Clone)]
pub(crate) struct PhysicsImpulse {
    pub(crate) kind: ImpulseKind,
    pub(crate) elapsed: f32,
    pub(crate) duration: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImpulseKind {
    Spin,
    Hop,
    Shake,
}

/// Live Character Preview Mode resource (present when Studio runs in
/// `kjk-studio character` mode, or when character hot-reload is active).
#[derive(Resource)]
pub(crate) struct CharacterState {
    pub(crate) game: Game,
    pub(crate) spec: CharacterPreviewSpec,
    /// `"neutral"` or a KOTOR/TSL module name (e.g. `"manm26ab"`, `"605dan"`).
    pub(crate) stage: String,
    /// World placement `[x, y, z]` (game metres) and yaw (degrees).
    pub(crate) at: [f32; 3],
    pub(crate) yaw_deg: f32,
    /// Neutral 3-point light rig azimuth in degrees.
    pub(crate) light_yaw_deg: f32,
    /// The neutral stage's light set (`light_sets::SETS`).
    pub(crate) light_set: String,
    /// Number of static stage models at the start of `LoadedScene.models`
    /// (everything from `stage_model_count..` belongs to the preview character
    /// and optional vanilla compare clone).
    pub(crate) stage_model_count: usize,
    /// Live Bevy root entities spawned for the current character models
    /// (despawned on Tier-2 reload without touching the stage!).
    pub(crate) char_entities: Vec<Entity>,
    /// Live blade indices added to `LiveBlades` by the preview character.
    pub(crate) char_blades: Vec<usize>,
    /// Model indices `(body, head)` of the active character in `LoadedScene.models`.
    pub(crate) body_model_idx: Option<usize>,
    pub(crate) head_model_idx: Option<usize>,
    pub(crate) head_rigid: HeadRigid,
    /// Available clips in the current body's supermodel chain `(name, length_s)`.
    pub(crate) available_clips: Vec<(String, f32)>,
    /// Unified, human-named clip catalog (`rest` + KOTOR supermodel clips +
    /// optional curated Jedi Academy retargeted clips).
    pub(crate) clip_catalog: Vec<ClipMeta>,
    pub(crate) active_clip: Option<String>,
    /// Exact duration (seconds) of the currently playing clip (`0.0` for `rest`).
    pub(crate) active_clip_len: f32,
    pub(crate) clip_playing: bool,
    pub(crate) clip_speed: f32,
    pub(crate) clip_time: f32,
    /// Active category filter in the animation browser.
    pub(crate) clip_category: AnimCategory,
    /// Curated multi-clip showcase reel playback state.
    pub(crate) reel: ActionReelState,
    /// Next clip queued by the showcase reel (or post-reload JA resume),
    /// applied cleanly on the next `run_pending_commands` tick.
    pub(crate) pending_reel_clip: Option<String>,
    /// The clip in `pending_reel_clip` was playing before the character was
    /// loaded again, so it goes on from the time it had.
    pub(crate) resumes_clip: bool,
    /// True when a local Jedi Academy install was detected (respects `KJK_NO_JA`).
    pub(crate) ja_available: bool,
    /// Lazily loaded JA humanoid rig (`kyle/model.glm`, `_humanoid.gla`, `animation.cfg`).
    pub(crate) ja_rig: Option<JaRigContext>,
    /// Retargeted JA clips cached per `(body_model_lower, clip_id_upper)`.
    pub(crate) ja_clip_cache: HashMap<(String, String), Arc<asset_odyssey::anim::AnimationIr>>,
    /// What Jedi Academy's own body does in the same clips.
    pub(crate) ja_keys: HashMap<(String, String), crate::anim_catalog::JaKeys>,
    /// Optional manual eyelid tuning override `(gain, max_turn_deg)` for Phase 3.
    pub(crate) eyelid_override: Option<(f32, f32)>,
    /// What the `face` commands asked of a head that has a face file.
    pub(crate) face: crate::face_cmd::FaceDesk,
    /// Active `.lip`/`.wav` speech preview.
    pub(crate) speech: Option<SpeechPreview>,
    /// Physics sandbox settings.
    pub(crate) physics_enabled: bool,
    pub(crate) wind_x: f32,
    pub(crate) impulse: Option<PhysicsImpulse>,
    /// Phase 4 diagnostic overlay & channel view, plus Phase 1 shader look-dev modes.
    pub(crate) debug: DebugMode,
    /// Enables character mesh self-shadowing (HW RT triangles / portrait contact shadows).
    pub(crate) self_shadow: bool,
    /// Enables calibrated linear HDR studio IBL on the neutral stage.
    pub(crate) studio_ibl: bool,
    /// Active portrait lens vertical field of view (degrees, default 26° ≈ 85 mm).
    pub(crate) fov_deg: f32,
    /// Backup of original textures while a channel visualization is active.
    pub(crate) channel_backup: BTreeMap<String, TextureIr>,
    /// Phase 4 side-by-side vanilla comparison toggle.
    pub(crate) compare_vanilla: bool,
    /// Live mesh/skeleton/dangly stats.
    pub(crate) stats: CharacterStats,
    /// Active Studio LOD override label (`"auto"`, `"high"`, `"medium"`, `"low"`).
    pub(crate) lod_override: String,
    /// In-flight 3-angle stitched triptych capture.
    pub(crate) triptych: Option<TriptychCapture>,
    /// Last completed triptych output path (or error message) for `live.json`.
    pub(crate) last_triptych: Option<String>,
    /// Pending manual reload or character-spec rebuild request.
    pub(crate) pending_reload: Option<PendingAction>,
    /// True once initial `spawn_scene` has spawned the initial character entities
    /// and we've indexed their `Entity` handles.
    pub(crate) initial_entities_bound: bool,
    /// Turntable orbit camera state (target, distance, yaw_deg, pitch_deg).
    pub(crate) orbit_target: [f32; 3],
    pub(crate) orbit_distance: f32,
    pub(crate) orbit_yaw_deg: f32,
    pub(crate) orbit_pitch_deg: f32,
    /// True when the mouse pointer is inside the 3D viewport (not over the
    /// sidebar or any floating egui layer).
    pub(crate) pointer_in_viewport: bool,
    /// True while a left/middle turntable drag started inside the 3D viewport.
    pub(crate) orbit_dragging: bool,
    /// UI search/input fields for the Character Preview panel.
    pub(crate) clip_filter: String,
    pub(crate) talk_input: String,
    pub(crate) hook_node_input: String,
    pub(crate) hook_mdl_input: String,
    pub(crate) stage_input: String,
    /// Rolling hot-reload latency samples (ms) for live benchmark reporting.
    pub(crate) reload_history_ms: Vec<(u64, &'static str, f64)>,
    /// Active parametric character builder recipe (`char controls|preset|set|equip|export`).
    pub(crate) builder_recipe: character_gen::recipe::CharacterRecipe,
    /// Optional starter equipment selected in the builder (`robe` / `armor`).
    pub(crate) builder_equip: Option<character_gen::recipe::EquipKind>,
    /// Optional `.mhrpack` path configured via `char mhr <path>` or `KJK_MHRPACK`.
    pub(crate) builder_mhrpack: Option<PathBuf>,
    /// Last `char export` structured summary reported in `live.json`.
    pub(crate) builder_last_export: Option<serde_json::Value>,
    /// Mounted mod directories for live re-mounting after `char export`.
    pub(crate) mounted_mods: Vec<PathBuf>,
    /// Timestamp of the last `Copy Repro` action for brief UI confirmation.
    pub(crate) repro_copied_at: Option<Instant>,
    /// Deferred `KJK-REPRO/1` snapshot waiting for an appearance/character reload to finish.
    pub(crate) pending_repro: Option<crate::repro::ReproSnapshot>,
    /// Live MakeHuman / MPFB2 slider recipes, asset catalog, and Blender worker bridge.
    pub(crate) mpfb: crate::mpfb::MpfbSliderState,
    /// The character creator, for characters with a version 2 slider bank.
    pub(crate) creator: crate::creator::Creator,
}

#[derive(Debug, Clone)]
pub(crate) enum PendingAction {
    /// Reload assets from disk (either from watcher diff or manual `reload`).
    Assets(Option<WatchChange>),
    /// Rebuild ONLY the character (equipment/mannequin/compare change).
    CharacterOnly,
    /// Switch character LOD & texture detail tier, re-capping all character textures.
    CharacterLod,
    /// Rebuild the whole stage (`--stage` switch or light rig rotation).
    FullStage,
}

impl CharacterState {
    pub(crate) fn new(
        game: Game,
        spec: CharacterPreviewSpec,
        stage: String,
        at: [f32; 3],
        yaw_deg: f32,
    ) -> Self {
        let mpfb = crate::mpfb::MpfbSliderState::new(spec.appearance, spec.body.as_deref());
        Self {
            game,
            spec,
            stage,
            at,
            yaw_deg,
            light_yaw_deg: 0.0,
            light_set: "studio".into(),
            stage_model_count: 0,
            char_entities: Vec::new(),
            char_blades: Vec::new(),
            body_model_idx: None,
            head_model_idx: None,
            head_rigid: HeadRigid::default(),
            available_clips: Vec::new(),
            clip_catalog: Vec::new(),
            active_clip: None,
            active_clip_len: 0.0,
            clip_playing: true,
            clip_speed: 1.0,
            clip_time: 0.0,
            clip_category: AnimCategory::All,
            reel: ActionReelState::default(),
            pending_reel_clip: None,
            resumes_clip: false,
            ja_available: false,
            ja_rig: None,
            ja_clip_cache: HashMap::new(),
            ja_keys: HashMap::new(),
            eyelid_override: None,
            face: crate::face_cmd::FaceDesk::default(),
            speech: None,
            physics_enabled: true,
            wind_x: 0.0,
            impulse: None,
            debug: DebugMode::Off,
            self_shadow: true,
            studio_ibl: true,
            fov_deg: PORTRAIT_FOV_DEG,
            channel_backup: BTreeMap::new(),
            compare_vanilla: false,
            stats: CharacterStats::default(),
            lod_override: "auto".into(),
            triptych: None,
            last_triptych: None,
            pending_reload: None,
            initial_entities_bound: false,
            orbit_target: [at[0], at[1], at[2] + 0.96],
            orbit_distance: 4.20,
            orbit_yaw_deg: yaw_deg,
            orbit_pitch_deg: -3.0,
            pointer_in_viewport: false,
            orbit_dragging: false,
            clip_filter: String::new(),
            talk_input: String::new(),
            hook_node_input: "gogglehook".into(),
            hook_mdl_input: String::new(),
            stage_input: String::new(),
            reload_history_ms: Vec::new(),
            builder_recipe: character_gen::recipe::CharacterRecipe::default(),
            builder_equip: None,
            builder_mhrpack: std::env::var_os("KJK_MHRPACK").map(PathBuf::from),
            builder_last_export: None,
            mounted_mods: Vec::new(),
            repro_copied_at: None,
            pending_repro: None,
            mpfb,
            creator: crate::creator::Creator::default(),
        }
    }

    /// Asks for a reload. Two commands in one frame may ask for different ones,
    /// so a smaller one never takes the place of a larger one that waits.
    pub(crate) fn ask_reload(&mut self, action: PendingAction) {
        let size = |action: &PendingAction| match action {
            PendingAction::CharacterOnly => 0,
            PendingAction::CharacterLod => 1,
            PendingAction::Assets(_) => 2,
            PendingAction::FullStage => 3,
        };
        let waiting = self.pending_reload.as_ref().map(size);
        if waiting.is_none_or(|waiting| size(&action) >= waiting) {
            self.pending_reload = Some(action);
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.pending_reload.is_some()
            || self.triptych.is_some()
            || self.pending_repro.is_some()
            || self.creator.is_busy()
    }

    /// Rebuilds the unified human-readable animation catalog for the current
    /// character's supermodel clips (plus curated `[JA]` clips when JA is present).
    pub(crate) fn refresh_clip_catalog(&mut self, resolver: &Resolver) {
        let twoda_descs = anim_catalog::load_twoda_descriptions(resolver);
        self.clip_catalog =
            anim_catalog::build_catalog(&self.available_clips, &twoda_descs, self.ja_available);
        if self.reel.active {
            let prev_id = self.reel.current_step().map(|s| s.clip_id.clone());
            self.reel.steps = anim_catalog::resolve_reel(self.reel.preset, &self.clip_catalog);
            if let Some(prev) = prev_id
                && let Some(pos) = self
                    .reel
                    .steps
                    .iter()
                    .position(|s| s.clip_id.eq_ignore_ascii_case(&prev))
            {
                self.reel.index = pos;
            } else {
                self.reel.index = 0;
            }
        }
    }

    pub(crate) fn active_clip_meta(&self) -> Option<&ClipMeta> {
        let active = self.active_clip.as_deref()?;
        self.clip_catalog
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(active))
    }

    pub(crate) fn active_clip_title(&self) -> String {
        if let Some(meta) = self.active_clip_meta() {
            meta.title.clone()
        } else if let Some(active) = self.active_clip.as_deref() {
            if active.eq_ignore_ascii_case("rest") {
                "Rest / Bind Pose (A-Pose)".into()
            } else {
                active.to_string()
            }
        } else {
            "Rest / Bind Pose (A-Pose)".into()
        }
    }

    pub(crate) fn ensure_ja_rig(&mut self) -> Result<&JaRigContext, String> {
        if self.ja_rig.is_none() {
            let loaded = JaRigContext::load()?;
            self.ja_rig = Some(loaded);
        }
        Ok(self.ja_rig.as_ref().expect("just loaded"))
    }

    /// Starts (or switches) a curated Showcase Reel and queues its first clip.
    pub(crate) fn start_reel(&mut self, preset: ReelPreset) -> Result<String, String> {
        let steps = anim_catalog::resolve_reel(preset, &self.clip_catalog);
        if steps.is_empty() {
            return Err(format!(
                "no playable clips found for {} reel on this character",
                preset.label()
            ));
        }
        let first_id = steps[0].clip_id.clone();
        let first_title = steps[0].title.clone();
        let count = steps.len();
        self.reel = ActionReelState {
            active: true,
            preset,
            steps,
            index: 0,
            step_elapsed_s: 0.0,
        };
        self.clip_playing = true;
        self.clip_time = 0.0;
        self.pending_reel_clip = Some(first_id.clone());
        Ok(format!(
            "ok: {} reel started ({count} moves, 1/{count}: {first_title} [{first_id}])",
            preset.label()
        ))
    }

    /// Steps the active Showcase Reel forward or backward (`+1` / `-1`).
    pub(crate) fn step_reel(&mut self, delta: isize) -> Result<String, String> {
        if self.reel.steps.is_empty() {
            self.reel.steps = anim_catalog::resolve_reel(self.reel.preset, &self.clip_catalog);
        }
        if self.reel.steps.is_empty() {
            return Err("no clips available for reel".into());
        }
        let len = self.reel.steps.len() as isize;
        self.reel.index = (self.reel.index as isize + delta).rem_euclid(len) as usize;
        self.reel.step_elapsed_s = 0.0;
        self.reel.active = true;
        self.clip_playing = true;
        self.clip_time = 0.0;
        let step = &self.reel.steps[self.reel.index];
        let msg = format!(
            "ok: reel {}/{}: {} [{}]",
            self.reel.index + 1,
            self.reel.steps.len(),
            step.title,
            step.clip_id
        );
        self.pending_reel_clip = Some(step.clip_id.clone());
        Ok(msg)
    }
}

/// Procedural studio light/softbox geometry shared by the HDRI cubemap,
/// 6-axis diffuse irradiance probe, and direct studio point lights.
const STUDIO_HEAD_CENTER: Vec3 = Vec3::new(0.0, 0.0, 1.55);

#[inline]
fn studio_smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Fast high-accuracy error function approximation (Abramowitz & Stegun 7.1.26,
/// max error < 1.5e-7) used for analytical energy-conserving softbox convolution.
#[inline]
fn erf_approx(x: f32) -> f32 {
    let sign = x.signum();
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * ax);
    let poly = t
        * (0.254_829_6
            + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
    sign * (1.0 - poly * (-ax * ax).exp())
}

/// Converts an IEEE-754 `f32` to IEEE-754 binary16 (`f16`) bits for `Rgba16Float`,
/// clamping overflow to the largest finite half (`65504.0`).
#[inline]
fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & ((1u32 << 23) - 1);
    if exp == 0xff {
        return if mant == 0 {
            sign | 0x7bff
        } else {
            sign | 0x7e00 | ((mant >> 13) as u16).max(1)
        };
    }
    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7bff;
    }
    if unbiased >= -14 {
        let h_exp = ((unbiased + 15) as u16) << 10;
        let round_bit = (mant >> 12) & 1;
        let sticky = u32::from((mant & 0x0fff) != 0);
        let h_mant = (mant >> 13) as u16;
        let rounded = h_mant + ((round_bit & (sticky | u32::from(h_mant & 1))) as u16);
        return sign | (h_exp + rounded).min(0x7bff);
    }
    if unbiased >= -24 {
        let shift = (-14 - unbiased) as u32;
        let full_mant = mant | (1u32 << 23);
        let h_mant = (full_mant >> (shift + 13)) as u16;
        return sign | h_mant;
    }
    sign
}

/// Unit direction in KOTOR game space (`Z` up, character faces `+X` at `yaw = 0`)
/// from azimuth (degrees from `+X` toward `+Y`) and elevation (degrees above XY plane),
/// rotated around `+Z` by `yaw_rad`.
#[inline]
fn studio_dir_game(az_deg: f32, el_deg: f32, yaw_rad: f32) -> Vec3 {
    let az = az_deg.to_radians() + yaw_rad;
    let el = el_deg.to_radians();
    let c_el = el.cos();
    Vec3::new(c_el * az.cos(), c_el * az.sin(), el.sin())
}

/// Evaluates an energy-conserving rectangular studio softbox convolved with an
/// angular Gaussian kernel of spread `sigma` (radians) in geodesic tangent space.
///
/// The exact 1D box-Gaussian integral
/// `0.5 * (erf((a + h) / (sqrt(2) * sigma)) - erf((a - h) / (sqrt(2) * sigma)))`
/// equals `1.0` inside the sharp softbox as `sigma -> 0` and automatically conserves
/// total integrated power (`2 * h` per axis) as `sigma` widens across roughness mips.
fn eval_studio_softbox(dir: Vec3, center: Vec3, half_w: f32, half_h: f32, sigma: f32) -> f32 {
    let cos_theta = dir.dot(center).clamp(-1.0, 1.0);
    let theta = cos_theta.acos();
    let fade = 1.0 - studio_smoothstep(2.35, std::f32::consts::PI, theta);
    if fade <= 0.0 {
        return 0.0;
    }
    let right = Vec3::Z.cross(center).normalize_or(Vec3::Y);
    let up = center.cross(right).normalize();
    let perp = dir - center * cos_theta;
    let perp_len = perp.length();
    let (ax, ay) = if perp_len > 1e-6 {
        let inv = theta / perp_len;
        (perp.dot(right) * inv, perp.dot(up) * inv)
    } else {
        (0.0, 0.0)
    };
    let inv_s = 1.0 / (std::f32::consts::SQRT_2 * sigma.max(1e-4));
    let ix = 0.5 * (erf_approx((ax + half_w) * inv_s) - erf_approx((ax - half_w) * inv_s));
    let iy = 0.5 * (erf_approx((ay + half_h) * inv_s) - erf_approx((ay - half_h) * inv_s));
    (ix * iy).max(0.0) * fade
}

/// Evaluates the calibrated photographic studio environment radiance (linear HDR)
/// for a KOTOR game-space direction `dir_game` (`Z` up), rotated by `yaw_rad` around `+Z`,
/// pre-filtered for linear `roughness` in `0.0..=1.0`.
///
/// When `include_direct` is `false`, omits the direct key & rim point-light softboxes
/// so diffuse 6-axis studio irradiance captures only the cool fill panel, dark neutral
/// cyclorama dome, and warm-neutral floor bounce without double-counting direct lights.
fn eval_studio_env(
    set: &LightSet,
    dir_game: Vec3,
    yaw_rad: f32,
    roughness: f32,
    include_direct: bool,
) -> Vec3 {
    let d = dir_game.normalize_or(Vec3::Z);
    let r = roughness.clamp(0.0, 1.0);
    let sigma = 0.02 + r * r * 1.15;

    // Dark neutral cyclorama dome and subtle warm-neutral 18% grey floor bounce.
    // Indirect diffuse probe integration uses a gently lifted studio bounce so
    // shadow-side facial planes hold photographic ~3.5:1-4:1 portrait contrast
    // without crushing ears/neck to black, while specular IBL keeps crisp contrast.
    let horizon_w = 0.14 + 0.56 * r;
    let sky_t = studio_smoothstep(-horizon_w, horizon_w, d.z);
    let zenith_t = d.z.max(0.0).powf(0.65);
    let part = usize::from(!include_direct);
    let sky = set.sky[part][0].lerp(set.sky[part][1], zenith_t);
    let nadir_t = (-d.z).max(0.0).powf(0.75);
    let floor = set.floor[part][0].lerp(set.floor[part][1], nadir_t);
    let mut radiance = floor.lerp(sky, sky_t);

    // The fill's panel lights the probe a little less than it shows in reflections.
    let lamps: &[(Lamp, f32)] = if include_direct {
        &[(set.fill, 1.0), (set.key, 1.0), (set.rim, 1.0)]
    } else {
        &[(set.fill, 0.78)]
    };
    for (lamp, share) in lamps {
        let lobe = eval_studio_softbox(
            d,
            studio_dir_game(lamp.azimuth, lamp.elevation, yaw_rad),
            lamp.size[0].to_radians(),
            lamp.size[1].to_radians(),
            sigma,
        );
        radiance += lamp.color * (lamp.panel * share * lobe);
    }

    radiance.max(Vec3::ZERO)
}

/// Maps WebGPU/Vulkan cubemap layer (`0..6`: `+X, -X, +Y, -Y, +Z, -Z`) and face
/// coordinates `(s, t)` in `[-1, 1]` (`u = (s + 1) / 2`, `v = (t + 1) / 2`, row 0 = `v = 0`)
/// to the exact 3D cube lookup vector (`dir_game`, Z-up) sampled by `odyssey.wesl`.
#[inline]
fn cubemap_face_dir(face: usize, s: f32, t: f32) -> Vec3 {
    let raw = match face {
        0 => Vec3::new(1.0, -t, -s),  // +X
        1 => Vec3::new(-1.0, -t, s),  // -X
        2 => Vec3::new(s, 1.0, t),    // +Y
        3 => Vec3::new(s, -1.0, -t),  // -Y
        4 => Vec3::new(s, -t, 1.0),   // +Z (sky in game space)
        _ => Vec3::new(-s, -t, -1.0), // -Z (ground in game space)
    };
    raw.normalize()
}

/// Builds the procedural calibrated photographic studio HDRI cubemap (`kjk_studio_hdri`,
/// `64x64` × 7 roughness-prefiltered `Rgba16Float` mips), matching 6-axis Bevy-space
/// gamma-encoded studio diffuse irradiance `[Vec3; 6]`, and key-light `uniform_room_light`
/// direction + half-angle `Vec4`.
fn build_studio_hdri(set: &LightSet, light_yaw_deg: f32) -> (TextureIr, [Vec3; 6], Vec4) {
    const BASE_DIM: usize = 64;
    const NUM_MIPS: usize = 7; // 64, 32, 16, 8, 4, 2, 1

    let yaw_rad = light_yaw_deg.to_radians();
    let one_f16 = f32_to_f16(1.0).to_le_bytes();
    let mut faces: Vec<Vec<Vec<u8>>> = Vec::with_capacity(6);

    for face in 0..6 {
        let mut chain: Vec<Vec<u8>> = Vec::with_capacity(NUM_MIPS);
        for mip in 0..NUM_MIPS {
            let dim = (BASE_DIM >> mip).max(1);
            let roughness = mip as f32 / (NUM_MIPS - 1) as f32;
            let mut bytes = vec![0u8; dim * dim * 8];
            let inv_dim = 1.0 / dim as f32;
            for y in 0..dim {
                let t = 2.0 * ((y as f32 + 0.5) * inv_dim) - 1.0;
                for x in 0..dim {
                    let s = 2.0 * ((x as f32 + 0.5) * inv_dim) - 1.0;
                    let dir = cubemap_face_dir(face, s, t);
                    let rgb = eval_studio_env(set, dir, yaw_rad, roughness, true);
                    let off = (y * dim + x) * 8;
                    bytes[off..off + 2].copy_from_slice(&f32_to_f16(rgb.x).to_le_bytes());
                    bytes[off + 2..off + 4].copy_from_slice(&f32_to_f16(rgb.y).to_le_bytes());
                    bytes[off + 4..off + 6].copy_from_slice(&f32_to_f16(rgb.z).to_le_bytes());
                    bytes[off + 6..off + 8].copy_from_slice(&one_f16);
                }
            }
            chain.push(bytes);
        }
        faces.push(chain);
    }

    let mips = faces[0].clone();
    let hdri = TextureIr {
        width: BASE_DIM as u32,
        height: BASE_DIM as u32,
        encoding: Encoding::Rgba16Float,
        mips,
        cube: true,
        frames: 1,
        facts: TextureFacts::default(),
        faces,
        frame_mips: Vec::new(),
    };

    // Matching 6-axis diffuse studio irradiance in Bevy world space
    // (`AXES` order in `light_probes.rs`: +X, -X, +Y, -Y, +Z, -Z), integrated over a
    // 128-point Fibonacci hemisphere per axis (indirect fill + cyclorama + floor bounce),
    // then gamma-encoded (`powf(1.0 / 2.2)`) for `probe_light` in `odyssey.wesl`.
    const BEVY_AXES: [Vec3; 6] = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    const SAMPLES: usize = 128;
    const GOLDEN_ANGLE: f32 = 2.399_963_2; // pi * (3 - sqrt(5))

    let mut irrad = [Vec3::ZERO; 6];
    for (slot, &axis_bevy) in BEVY_AXES.iter().enumerate() {
        // Inverse of `game_to_bevy`: Bevy (x, y, z) -> game (x, -z, y).
        let n_game = Vec3::new(axis_bevy.x, -axis_bevy.z, axis_bevy.y).normalize();
        let (tangent, bitangent) = n_game.any_orthonormal_pair();
        let mut accum = Vec3::ZERO;
        for i in 0..SAMPLES {
            // Uniform hemisphere cosine-weighted integral: E = (2/N) * sum L(w) * cos(theta).
            let cos_theta = (i as f32 + 0.5) / SAMPLES as f32;
            let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
            let phi = i as f32 * GOLDEN_ANGLE;
            let (s_phi, c_phi) = phi.sin_cos();
            let w = (n_game * cos_theta + (tangent * c_phi + bitangent * s_phi) * sin_theta)
                .normalize();
            let radiance = eval_studio_env(set, w, yaw_rad, 0.0, false);
            accum += radiance * cos_theta;
        }
        let linear = (accum * (2.0 / SAMPLES as f32)).clamp(Vec3::ZERO, Vec3::ONE);
        irrad[slot] = Vec3::new(
            linear.x.powf(1.0 / 2.2),
            linear.y.powf(1.0 / 2.2),
            linear.z.powf(1.0 / 2.2),
        );
    }

    let key_dir_game = studio_dir_game(set.key.azimuth, set.key.elevation, yaw_rad);
    let key_dir_bevy = (game_to_bevy() * key_dir_game).normalize();
    let room_light = key_dir_bevy.extend(set.softness);

    (hdri, irrad, room_light)
}

/// Builds a calibrated dark-neutral 1 m studio floor + rotatable 2-light
/// photographic key/rim rig (paired with the procedural HDRI cubemap & 6-axis
/// studio diffuse irradiance probe).
fn neutral_stage_models(
    set: &LightSet,
    light_yaw_deg: f32,
) -> (Vec<Placed>, BTreeMap<String, TextureIr>) {
    // 10 m x 10 m dark-neutral matte floor at z = 0 so cast shadows read cleanly.
    let half = 5.0_f32;
    let floor_ir = ModelIr {
        name: "kjk_studio_neutral_floor".into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: "root".into(),
            parent: None,
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes: vec![MeshIr {
            node: 0,
            positions: vec![
                [-half, -half, 0.0],
                [half, -half, 0.0],
                [half, half, 0.0],
                [-half, half, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            uv1: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            uv2: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: Some("kjk_studio_grid".into()),
            lightmap: None,
            transparency_hint: 0,
            skinned: false,
            shadow: false,
            self_illum: [0.0; 3],
            alpha: 1.0,
            ambient: [0.75, 0.75, 0.78],
            diffuse: [0.85, 0.85, 0.88],
            uv_scroll: None,
            skin: None,
            dangly: None,
            referenced: false,
        }],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };

    // Subtle dark-neutral matte 1 m tile grid texture (v = 72..90) so the floor
    // never competes visually with the character and cleanly displays cast shadows.
    let side = 128usize;
    let mut rgba = vec![0u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let line = x == 0 || y == 0 || x == side - 1 || y == side - 1;
            let sub = x == side / 2 || y == side / 2;
            let v = if line {
                72
            } else if sub {
                80
            } else {
                88
            };
            let idx = (y * side + x) * 4;
            rgba[idx] = v;
            rgba[idx + 1] = v;
            rgba[idx + 2] = v + 2;
            rgba[idx + 3] = 255;
        }
    }
    let grid_tex = TextureIr {
        width: side as u32,
        height: side as u32,
        encoding: Encoding::Rgba8,
        mips: vec![rgba],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            two_sided: false,
            ..TextureFacts::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };

    // Point lights stand at the middle of the set's panels. The main light is 4.5 m
    // from the head's middle and the others are 4.2 m from it.
    // Diffuse fill & floor bounce come from the 6-axis studio irradiance probe + HDRI IBL.
    let yaw = light_yaw_deg.to_radians();
    let key_dir = studio_dir_game(set.key.azimuth, set.key.elevation, yaw);
    let rim_dir = studio_dir_game(set.rim.azimuth, set.rim.elevation, yaw);
    let key_pos = (STUDIO_HEAD_CENTER + key_dir * 4.5).to_array();
    let rim_pos = (STUDIO_HEAD_CENTER + rim_dir * 4.2).to_array();
    let fill_dir = studio_dir_game(set.fill.azimuth, set.fill.elevation, yaw);
    let fill_pos = (STUDIO_HEAD_CENTER + fill_dir * 4.2).to_array();
    let light_specs = [
        (
            "key_light",
            key_pos,
            set.key.color.to_array(),
            26.0,
            set.key.power,
            true,
        ),
        (
            "rim_light",
            rim_pos,
            set.rim.color.to_array(),
            22.0,
            set.rim.power,
            false,
        ),
        (
            "fill_light",
            fill_pos,
            set.fill.color.to_array(),
            22.0,
            set.fill.power,
            false,
        ),
    ];
    let mut light_nodes = vec![NodeIr {
        name: "rig_root".into(),
        parent: None,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: false,
    }];
    let mut lights = Vec::with_capacity(light_specs.len());
    let light_specs = light_specs.into_iter().filter(|spec| spec.4 > 0.0);
    for (i, (name, pos, color, radius, multiplier, shadow)) in light_specs.enumerate() {
        let node_idx = i + 1;
        let mut world = IDENTITY;
        world[0][3] = pos[0];
        world[1][3] = pos[1];
        world[2][3] = pos[2];
        light_nodes.push(NodeIr {
            name: name.into(),
            parent: Some(0),
            translation: pos,
            rotation: [0.0, 0.0, 0.0, 1.0],
            world,
            animated: false,
        });
        lights.push(LightIr {
            node: node_idx,
            color,
            radius,
            multiplier,
            ambient_only: false,
            dynamic_type: 1,
            shadow,
        });
    }
    let rig_ir = ModelIr {
        name: "kjk_studio_light_rig".into(),
        supermodel: None,
        nodes: light_nodes,
        meshes: Vec::new(),
        lights,
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };

    let models = vec![
        Placed {
            is_static: false,
            ..Placed::at(floor_ir, [0.0; 3])
        },
        Placed {
            is_static: true,
            ..Placed::at(rig_ir, [0.0; 3])
        },
    ];
    let mut textures = BTreeMap::new();
    textures.insert("kjk_studio_grid".into(), grid_tex);
    (models, textures)
}

/// Returns `true` for procedural neutral-stage textures that do not exist in game VFS.
fn is_studio_procedural_texture(name: &str) -> bool {
    matches!(
        name,
        "kjk_studio_neutral_floor" | "kjk_studio_grid" | "kjk_studio_hdri"
    )
}

/// Computes live mesh/triangle/vertex/bone/dangly statistics for the placed
/// character models.
pub(crate) fn compute_stats(
    models: &[Placed],
    body_idx: Option<usize>,
    head_idx: Option<usize>,
    textures: &BTreeMap<String, TextureIr>,
    lod_label: &str,
) -> CharacterStats {
    let mut texture_bytes = 0usize;
    let mut texture_count = 0usize;
    for (name, tex) in textures {
        if is_studio_procedural_texture(name) {
            continue;
        }
        texture_count += 1;
        texture_bytes += tex.mips_byte_size();
    }
    let mut stats = CharacterStats {
        textures: texture_count,
        texture_bytes,
        lod: lod_label.to_string(),
        body_model: body_idx
            .and_then(|i| models.get(i))
            .map_or_else(String::new, |m| m.ir.name.clone()),
        head_model: head_idx
            .and_then(|i| models.get(i))
            .map(|m| m.ir.name.clone()),
        ..CharacterStats::default()
    };
    for placed in models {
        stats.bones += placed.ir.nodes.len();
        for mesh in &placed.ir.meshes {
            stats.meshes += 1;
            stats.vertices += mesh.positions.len();
            stats.triangles += mesh.indices.len() / 3;
            if let Some(d) = &mesh.dangly {
                stats.dangly_meshes += 1;
                stats.dangly_vertices += d.constraints.len();
            }
        }
    }
    stats
}

/// Builds a complete initial `LoadedScene` for Character Preview Mode — either
/// on the lightweight neutral studio stage OR on a real KOTOR/TSL module stage.
pub(crate) fn build_character_scene(
    resolver: &Resolver,
    install: &kjk_game::installs::Install,
    char_state: &mut CharacterState,
    lighting_mode: kjk_game::light_mode::Mode,
) -> Result<LoadedScene, String> {
    let started = Instant::now();
    let is_neutral = char_state.stage.eq_ignore_ascii_case("neutral");
    let set = light_sets::named(&char_state.light_set);
    let mut scene = if is_neutral {
        let (studio_hdri, studio_irrad, studio_room_light) =
            build_studio_hdri(set, char_state.light_yaw_deg);
        let (stage_models, mut stage_textures) =
            neutral_stage_models(set, char_state.light_yaw_deg);
        stage_textures.insert("kjk_studio_hdri".into(), studio_hdri);
        LoadedScene {
            loose: None,
            name: "character_neutral".into(),
            game: Some(char_state.game),
            models: stage_models,
            textures: stage_textures,
            images: Default::default(),
            missing: Vec::new(),
            missing_body_textures: Vec::new(),
            default_envmap: Some("kjk_studio_hdri".into()),
            camera_styles: Default::default(),
            probes: Arc::new(kjk_game::light_probes::AreaProbes {
                uniform: Some(studio_irrad),
                uniform_room_light: Some(studio_room_light),
                ..kjk_game::light_probes::AreaProbes::default()
            }),
            lightmaps: false,
            baked: false,
            lighting_mode,
            level_data: Arc::clone(install.level_data()),
            dark_unlit: false,
            stored_lightmaps: BTreeMap::new(),
            water_sdf: None,
            surroundings: None,
            look: None,
            builds: Default::default(),
            entry: Some((char_state.at, [0.0, 1.0])),
            missing_models: Vec::new(),
            rooms: Vec::new(),
            own_fx: Vec::new(),
            instances: 0,
            creatures: 0,
            creature_refusals: Vec::new(),
            missing_clips: Vec::new(),
            creature_notes: Vec::new(),
            weapons: 0,
            ambient: [0.0, 0.0, 0.0],
            fog: Some(kjk_game::lights::Fog {
                color: set.backdrop,
                near: 40.0,
                far: 90.0,
            }),
            cameras: Vec::new(),
            pull_backs: Vec::new(),
            map: None,
            cutscene_models: BTreeMap::new(),
            lit: true,
            blades: Vec::new(),
            shown: Vec::new(),
            effects: kjk_game::viewer::Effects::default(),
            doors: Vec::new(),
            instance_models: BTreeMap::new(),
            lamps: Vec::new(),
            sun: None,
            creature_views: Vec::new(),
            arms: BTreeMap::new(),
            sound: None,
            grass: None,
            weather: kjk_game::viewer::SceneWeather::default(),
            ambient_effects: Vec::new(),
        }
    } else {
        let mod_resolver = install.resolver(Some(&char_state.stage))?;
        let module_ir = asset_odyssey::module::ModuleIr::build(
            &char_state.stage,
            &ResolverSource(&mod_resolver),
        )
        .map_err(|refusal| format!("{}: {refusal:?}", char_state.stage))?;
        let area_idx = module_ir
            .areas
            .iter()
            .position(|a| a.resref == module_ir.entry_area)
            .unwrap_or(0);
        let mut loaded = kjk_game::viewer::module_scene_with(
            &mod_resolver,
            char_state.game,
            &module_ir,
            area_idx,
            Arc::clone(install.level_data()),
            None,
        )?;
        // Default placement to module entry if the user left `at` at origin.
        if char_state.at == [0.0, 0.0, 0.0]
            && let Some((entry_pos, _)) = loaded.entry
        {
            char_state.at = entry_pos;
            char_state.orbit_target = [entry_pos[0], entry_pos[1], entry_pos[2] + 0.96];
        }
        loaded.models.retain(|m| m.is_static || m.clip.is_none());
        loaded
    };

    char_state.stage_model_count = scene.models.len();
    let mut loader = CreatureLoad::default();
    loader.default_envmap = scene.default_envmap.clone();
    let facing_rad = char_state.yaw_deg.to_radians();
    let view = loader.place_character_preview(
        (resolver, char_state.game),
        &char_state.spec,
        (char_state.at, facing_rad),
        &mut scene.models,
    )?;
    if view.is_none() {
        return Err(format!(
            "character did not resolve ({})",
            loader.why_not_drawn((0, 0))
        ));
    }
    let view = view.expect("checked Some above");
    let body_idx = view.body;
    let head_idx = kjk_game::face::hung_head(&scene.models, body_idx);
    (char_state.creator).dress(
        resolver,
        &char_state.mounted_mods,
        &mut scene.models,
        body_idx,
        head_idx,
    );

    // Populate supermodel clip catalog + optional JA combat catalog (Phase 3).
    char_state.ja_available = anim_catalog::ja_install_available();
    char_state.available_clips = kjk_game::viewer::list_clips_in_chain(
        &mut loader.models,
        resolver,
        &scene.models[body_idx].ir,
    );
    char_state.refresh_clip_catalog(resolver);
    char_state.active_clip = scene.models[body_idx].clip.as_ref().map(|c| c.name.clone());
    char_state.active_clip_len = scene.models[body_idx]
        .clip
        .as_ref()
        .map_or(0.0, |c| c.length);

    // Optional Phase 4 side-by-side vanilla comparison clone (offset +1.1 m X,
    // using `Resolver::stock` + namespaced `stock::` texture keys so stock and
    // modded textures of the same name never collide!).
    let mut stock_textures = BTreeMap::new();
    if char_state.compare_vanilla
        && let Ok(stock_resolver) = Resolver::stock(
            char_state.game,
            &install.index,
            vfs::resolver::TextureQuality::High,
        )
    {
        let stock_start = scene.models.len();
        let mut stock_loader = CreatureLoad::default();
        stock_loader.default_envmap = scene.default_envmap.clone();
        let compare_pos = [char_state.at[0] + 1.15, char_state.at[1], char_state.at[2]];
        if let Ok(Some(_)) = stock_loader.place_character_preview(
            (&stock_resolver, char_state.game),
            &char_state.spec,
            (compare_pos, facing_rad),
            &mut scene.models,
        ) {
            let (raw_stock_tex, _) =
                kjk_game::viewer::textures(&stock_resolver, &scene.models[stock_start..]);
            for placed in &mut scene.models[stock_start..] {
                for mesh in &mut placed.ir.meshes {
                    if let Some(tex) = mesh.texture.as_mut() {
                        *tex = format!("stock::{tex}");
                    }
                }
            }
            for (k, v) in raw_stock_tex {
                stock_textures.insert(format!("stock::{k}"), v);
            }
        }
    }

    // On the neutral studio stage, ensure every body/head with a worn envmap uses
    // our calibrated linear HDR `kjk_studio_hdri` cubemap instead of an sRGB game cubemap.
    if is_neutral {
        for placed in &mut scene.models[char_state.stage_model_count..] {
            if placed.envmap.is_some() {
                placed.envmap = Some(kjk_game::viewer::WornEnvMap(Some("kjk_studio_hdri".into())));
            }
        }
    }

    let (char_textures, mut missing) =
        kjk_game::viewer::textures(resolver, &scene.models[char_state.stage_model_count..]);
    missing.retain(|m| !is_studio_procedural_texture(m));
    scene.textures.extend(char_textures);
    char_state.creator.textures_read(|_| true);
    (char_state.creator).paint(resolver, &scene.models[body_idx], &mut scene.textures);
    scene.textures.extend(stock_textures);
    scene.missing.extend(missing);
    scene.creatures = 1;
    scene.weapons = loader.weapons;
    scene.missing_models.extend(loader.missing_models);
    scene.creature_refusals.extend(loader.refusals);
    if let Some(fx) = view.fx.clone() {
        scene.own_fx.push(fx);
    }
    char_state.body_model_idx = Some(body_idx);
    char_state.head_model_idx = head_idx;
    char_state.stats = compute_stats(
        &scene.models[char_state.stage_model_count..],
        Some(body_idx - char_state.stage_model_count),
        head_idx.map(|h| h - char_state.stage_model_count),
        &scene.textures,
        &char_state.lod_override,
    );
    char_state.head_rigid = view.head_rigid.clone();
    scene.creature_views.push(view);
    char_state.initial_entities_bound = false;
    char_state.char_entities.clear();
    char_state.char_blades.clear();

    info!(
        target: "studio",
        "built character stage '{}' in {:.1} ms ({} tris, {} meshes, {} textures)",
        char_state.stage,
        started.elapsed().as_secs_f64() * 1000.0,
        char_state.stats.triangles,
        char_state.stats.meshes,
        char_state.stats.textures
    );
    Ok(scene)
}

/// Camera presets relative to the character's position & facing (game coords,
/// metres, degrees) using the default 26° portrait lens (~85 mm full-frame).
pub(crate) fn camera_preset_pose(
    preset: &str,
    at: [f32; 3],
    yaw_deg: f32,
) -> Option<(console::CameraPose, [f32; 3], f32, f32, f32)> {
    camera_preset_pose_fov(preset, at, yaw_deg, PORTRAIT_FOV_DEG)
}

/// Camera presets relative to the character's position & facing with an explicit
/// vertical FOV (`fov_deg`).
pub(crate) fn camera_preset_pose_fov(
    preset: &str,
    at: [f32; 3],
    yaw_deg: f32,
    fov_deg: f32,
) -> Option<(console::CameraPose, [f32; 3], f32, f32, f32)> {
    // Character faces `yaw_deg` (where 0 = +X, 90 = +Y; in KOTOR facing 0 faces +Y
    // after `-90°` turn in `place_look`, so `front_angle = yaw_deg`).
    // Distances calibrated for the 26° vertical portrait lens (~85 mm full-frame).
    let (dist, rel_yaw, z_target, pitch) = match preset.to_ascii_lowercase().as_str() {
        "front" | "full" => (4.65, 0.0, 0.88, -3.0),
        "back" => (4.65, 180.0, 0.88, -3.0),
        "flank" | "right" => (4.55, -75.0, 0.88, -3.0),
        "left" => (4.55, 75.0, 0.88, -3.0),
        "face" | "head" => (1.05, 14.0, 1.56, -2.0),
        "eyes" => (0.62, 4.0, 1.59, 0.0),
        "macro" => (0.30, 18.0, 1.56, 0.0),
        "mouth" => (0.58, 8.0, 1.51, 2.0),
        "nape" => (1.15, 165.0, 1.52, -4.0),
        "hips" | "flaps" => (2.40, -35.0, 0.85, -6.0),
        _ => return None,
    };
    let orbit_yaw = yaw_deg + rel_yaw;
    let target = [at[0], at[1], at[2] + z_target];
    let pose = orbit_to_camera_pose_fov(target, dist, orbit_yaw, pitch, fov_deg);
    Some((pose, target, dist, orbit_yaw, pitch))
}

/// Converts `(target, distance, orbit_yaw_deg, pitch_deg)` into a `CameraPose`
/// looking at `target` with the default 26° portrait lens.
#[allow(dead_code)]
pub(crate) fn orbit_to_camera_pose(
    target: [f32; 3],
    distance: f32,
    orbit_yaw_deg: f32,
    pitch_deg: f32,
) -> console::CameraPose {
    orbit_to_camera_pose_fov(target, distance, orbit_yaw_deg, pitch_deg, PORTRAIT_FOV_DEG)
}

/// Converts `(target, distance, orbit_yaw_deg, pitch_deg, fov_deg)` into a
/// `CameraPose` looking at `target`.
pub(crate) fn orbit_to_camera_pose_fov(
    target: [f32; 3],
    distance: f32,
    orbit_yaw_deg: f32,
    pitch_deg: f32,
    fov_deg: f32,
) -> console::CameraPose {
    let yaw_rad = orbit_yaw_deg.to_radians();
    let pitch_rad = pitch_deg.to_radians();
    // Place camera at `target + offset` looking back towards `target`.
    let horiz = distance * pitch_rad.cos();
    let cam_x = target[0] + horiz * yaw_rad.cos();
    let cam_y = target[1] + horiz * yaw_rad.sin();
    let cam_z = target[2] - distance * pitch_rad.sin();
    let look_yaw = (orbit_yaw_deg + 180.0).rem_euclid(360.0);
    console::CameraPose {
        position: [cam_x, cam_y, cam_z],
        yaw: look_yaw,
        pitch: pitch_deg,
        fov: Some(fov_deg),
    }
}

/// Attempts **Tier-1 Ultra-Fast In-Place Texture Hot-Reload** for a batch of
/// modified `.tpc`/`.tga` files. Returns `Ok(Some(updated_count))` if every
/// changed texture was swapped directly in `SharedImages` + `Assets<Image>`
/// with ZERO entity despawns or scene rebuilds, or `Ok(None)` if any changed
/// file is not yet in `SharedImages` (so caller escalates to Tier 2).
fn try_tier1_texture_reload(
    resolver: &Resolver,
    modified_paths: &[PathBuf],
    scene: &mut LoadedScene,
    images: &mut Assets<Image>,
) -> Result<Option<usize>, String> {
    let mut updated = 0usize;
    for path in modified_paths {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            return Ok(None);
        };
        let lower = stem.to_ascii_lowercase();
        // Check if this file is a companion map (`_n`, `_rm`, `_h`, `_g`) or a base diffuse map.
        let companion_key = companion_key_for_stem(&lower);
        if let Some(ref key) = companion_key {
            if !scene.images.has_loaded(key, images) {
                // Brand-new companion map not yet bound to any material -> escalate to Tier 2.
                return Ok(None);
            }
            let Some(tex) = kjk_game::viewer::companion_texture_arc(resolver, &lower, Some(key))
            else {
                return Err(format!("companion texture {lower} failed to decode"));
            };
            let tex = kjk_game::scene::cap_companion_texture((*tex).clone());
            if !scene.images.replace_variants(key, &tex, images) {
                return Ok(None);
            }
            // Keep capped CPU metadata accurate for `texture_bytes`.
            scene.textures.insert(key.clone(), tex);
            updated += 1;
        } else {
            let key = scene
                .textures
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&lower))
                .cloned()
                .unwrap_or_else(|| lower.clone());
            if !scene.images.has_loaded(&key, images) {
                // Texture isn't on the currently loaded character — nothing to swap, still fast!
                continue;
            }
            let Some(tex) = kjk_game::viewer::texture_arc(resolver, &lower) else {
                return Err(format!("texture {lower} failed to decode"));
            };
            let tex = kjk_game::scene::cap_scene_texture((*tex).clone(), false);
            if !scene.images.replace_variants(&key, &tex, images) {
                return Ok(None);
            }
            scene.textures.insert(key, tex);
            updated += 1;
        }
    }
    Ok(Some(updated))
}

fn companion_key_for_stem(stem_lower: &str) -> Option<String> {
    for (suffix, tag) in [
        ("_n", ".kjk_n"),
        ("_rm", ".kjk_rm"),
        ("_h", ".kjk_h"),
        ("_g", ".kjk_g"),
        ("_w", ".kjk_w"),
    ] {
        if let Some(base) = stem_lower.strip_suffix(suffix)
            && !base.is_empty()
        {
            return Some(format!("{base}{tag}"));
        }
    }
    None
}

/// Performs **Tier-2 Ultra-Fast Character-Only Respawn**:
/// - Keeps the stage (neutral floor+lights OR full KOTOR module rooms) untouched!
/// - Validates and builds the new character BEFORE despawning the old one (so a
///   corrupt `.mdl` never blanks or crashes the viewport!).
/// - Uses `viewer::textures_incremental` + `SharedImages` so unchanged 4K
///   textures incur **0 MB memcpy and 0 MB GPU upload**!
#[allow(clippy::too_many_arguments)]
fn run_tier2_character_respawn(
    commands: &mut Commands,
    resolver: &Resolver,
    install: &kjk_game::installs::Install,
    char_state: &mut CharacterState,
    scene: &mut LoadedScene,
    scene_root: Entity,
    models_param: &mut dyn SpawnModels,
    lives: &mut LiveBlades,
    scene_models: &Query<(Entity, &SceneModel)>,
    dirty_stems: &BTreeSet<String>,
) -> Result<&'static str, String> {
    // Fast Tier-2 Head-Only Sub-Path: if ONLY the head model (`.mdl`/`.mdx`)
    // changed while the body stayed untouched, despawn & respawn ONLY the head
    // entity under the existing `headhook` node so a 50k-tri body never rebuilds!
    if !dirty_stems.is_empty()
        && !char_state.creator.is_active()
        && let (Some(head_idx), Some(body_idx)) =
            (char_state.head_model_idx, char_state.body_model_idx)
        && let (Some(head_placed), Some(body_placed)) =
            (scene.models.get(head_idx), scene.models.get(body_idx))
        && dirty_stems.len() == 1
        && dirty_stems.contains(&head_placed.ir.name.to_ascii_lowercase())
        && !dirty_stems.contains(&body_placed.ir.name.to_ascii_lowercase())
        && char_state.spec.headgear.is_none()
        && !char_state.compare_vanilla
        && let Some((old_head_entity, _)) = scene_models.iter().find(|(_, sm)| sm.index == head_idx)
        && let Some((_, body_sm)) = scene_models.iter().find(|(_, sm)| sm.index == body_idx)
        && let Some((_, hook_node)) = head_placed.hook
        && let Some(&hook_entity) = body_sm.nodes.get(hook_node)
    {
        let head_name = head_placed.ir.name.clone();
        let mut head_ir = match kjk_game::viewer::model(resolver, &head_name)? {
            Some(ir) => ir,
            None => return Err(format!("head model {head_name}.mdl missing")),
        };
        kjk_game::viewer::retexture_head(&mut head_ir, char_state.spec.head_tex.as_deref());
        let mut cache = BTreeMap::new();
        let rigid = kjk_game::viewer::head_rigid_in_chain(
            &mut cache,
            resolver,
            char_state.game,
            &body_placed.ir,
            &head_ir,
        )?;
        let head_clip = body_placed.clip.as_ref().map(|body_clip| {
            let lids = char_state
                .eyelid_override
                .and_then(|(g, m)| kjk_game::model_file::LidGain::new(g, m))
                .or(rigid.lids);
            kjk_game::model_file::lids(
                &kjk_game::viewer::held_at_rest(body_clip, rigid.rest_turns.as_deref()),
                &head_ir,
                lids,
            )
        });
        let mut new_head_placed = head_placed.clone();
        new_head_placed.ir = head_ir;
        new_head_placed.clip = head_clip;
        let _ = kjk_game::viewer::textures_incremental(
            resolver,
            std::iter::once(&new_head_placed),
            &mut scene.textures,
            dirty_stems,
        );
        commands.entity(old_head_entity).despawn();
        scene.models[head_idx] = new_head_placed;
        let area_light = scene.area_light();
        let mut spawner = models_param.spawner(
            (&scene.textures, Some(&scene.images)),
            area_light,
            Batch {
                bakes: true,
                unowned: false,
                arrived: false,
            },
        );
        let (_, _) = spawner.model(
            commands,
            (&scene.models[head_idx], head_idx, false),
            (hook_entity, Transform::IDENTITY),
        );
        spawner.animate();
        char_state.head_rigid = rigid;
        let stage_base = char_state.stage_model_count;
        char_state.stats = compute_stats(
            &scene.models[stage_base..],
            Some(body_idx - stage_base),
            Some(head_idx - stage_base),
            &scene.textures,
            &char_state.lod_override,
        );
        char_state.speech = None;
        return Ok("tier2_head_only");
    }

    let mut new_models: Vec<Placed> = Vec::new();
    let mut loader = CreatureLoad::default();
    loader.default_envmap = scene.default_envmap.clone();
    let facing_rad = char_state.yaw_deg.to_radians();
    let view = loader.place_character_preview(
        (resolver, char_state.game),
        &char_state.spec,
        (char_state.at, facing_rad),
        &mut new_models,
    )?;
    let Some(mut view) = view else {
        return Err(format!(
            "character failed to load ({})",
            loader.why_not_drawn((0, 0))
        ));
    };
    let stage_base = char_state.stage_model_count;
    // Offset hook parent indices from `0..` to `stage_base..` so they match `scene.models`.
    for placed in &mut new_models {
        if let Some((parent, node)) = placed.hook {
            placed.hook = Some((parent + stage_base, node));
        }
    }
    view.body += stage_base;
    let body_idx = view.body;
    let head_idx = kjk_game::face::hung_head(&new_models, body_idx - stage_base)
        .or_else(|| {
            new_models
                .iter()
                .position(|p| p.attach.is_some() && p.hook.map(|(on, _)| on) == Some(body_idx))
        })
        .map(|i| i + stage_base);
    (char_state.creator).dress(
        resolver,
        &char_state.mounted_mods,
        &mut new_models,
        body_idx - stage_base,
        head_idx.map(|head| head - stage_base),
    );

    // Optional Phase 4 vanilla comparison clone.
    let mut stock_textures = BTreeMap::new();
    if char_state.compare_vanilla
        && let Ok(stock_resolver) = Resolver::stock(
            char_state.game,
            &install.index,
            vfs::resolver::TextureQuality::High,
        )
    {
        let stock_local_start = new_models.len();
        let mut stock_loader = CreatureLoad::default();
        stock_loader.default_envmap = scene.default_envmap.clone();
        let compare_pos = [char_state.at[0] + 1.15, char_state.at[1], char_state.at[2]];
        if let Ok(Some(_)) = stock_loader.place_character_preview(
            (&stock_resolver, char_state.game),
            &char_state.spec,
            (compare_pos, facing_rad),
            &mut new_models,
        ) {
            for placed in &mut new_models[stock_local_start..] {
                if let Some((parent, node)) = placed.hook {
                    placed.hook = Some((parent + stage_base, node));
                }
            }
            let (raw_stock, _) =
                kjk_game::viewer::textures(&stock_resolver, &new_models[stock_local_start..]);
            for placed in &mut new_models[stock_local_start..] {
                for mesh in &mut placed.ir.meshes {
                    if let Some(tex) = mesh.texture.as_mut() {
                        *tex = format!("stock::{tex}");
                    }
                }
            }
            for (k, v) in raw_stock {
                stock_textures.insert(format!("stock::{k}"), v);
            }
        }
    }

    // Keep neutral studio characters bound to the calibrated linear HDR `kjk_studio_hdri`.
    if char_state.stage.eq_ignore_ascii_case("neutral") {
        for placed in &mut new_models {
            if placed.envmap.is_some() {
                placed.envmap = Some(kjk_game::viewer::WornEnvMap(Some("kjk_studio_hdri".into())));
            }
        }
    }

    // Incrementally load ONLY missing or dirty textures (zero copy for unchanged 4K maps!).
    let (mut updated_keys, _missing) = kjk_game::viewer::textures_incremental(
        resolver,
        &new_models,
        &mut scene.textures,
        dirty_stems,
    );
    (char_state.creator).textures_read(|name| updated_keys.iter().any(|k| k.starts_with(name)));
    updated_keys.extend(char_state.creator.paint(
        resolver,
        &new_models[body_idx - stage_base],
        &mut scene.textures,
    ));
    scene.textures.extend(stock_textures);
    // Replace any dirty textures that were already uploaded in `SharedImages` in-place!
    {
        let images = models_param.images();
        for key in &updated_keys {
            if let Some(tex) = scene.textures.get(key) {
                scene.images.replace_variants(key, tex, images);
            }
        }
    }

    // Refresh clip catalog only when body model changed or list is empty.
    let body_local = body_idx - stage_base;
    let body_changed = !char_state
        .stats
        .body_model
        .eq_ignore_ascii_case(&new_models[body_local].ir.name);
    let prev_ja_clip = char_state
        .active_clip
        .clone()
        .filter(|id| anim_catalog::is_ja_clip_id(id));
    // A retargeted clip is made for one skeleton, and a repacked body keeps
    // its name, so no cached clip outlives the body it was made for.
    char_state.ja_clip_cache.clear();
    char_state.ja_keys.clear();
    if char_state.available_clips.is_empty() || body_changed {
        char_state.available_clips = kjk_game::viewer::list_clips_in_chain(
            &mut loader.models,
            resolver,
            &new_models[body_local].ir,
        );
        char_state.refresh_clip_catalog(resolver);
    }
    char_state.active_clip = new_models[body_local].clip.as_ref().map(|c| c.name.clone());
    char_state.active_clip_len = new_models[body_local]
        .clip
        .as_ref()
        .map_or(0.0, |c| c.length);
    if let Some(ja_id) = prev_ja_clip
        && char_state.pending_reel_clip.is_none()
    {
        char_state.pending_reel_clip = Some(ja_id);
        char_state.resumes_clip = true;
    }

    // Everything validated cleanly! Now despawn ONLY the old character entities.
    for entity in char_state.char_entities.drain(..) {
        commands.entity(entity).despawn();
    }
    char_state.char_blades.clear();

    // Replace `scene.models[stage_base..]` with `new_models`.
    scene.models.truncate(stage_base);
    scene.models.extend(new_models);
    char_state.head_rigid = view.head_rigid.clone();
    scene.creature_views.clear();
    scene.creature_views.push(view);

    // Spawn ONLY the new character models under `scene_root`, sharing all unchanged GPU images!
    let area_light = scene.area_light();
    let mut spawner = models_param.spawner(
        (&scene.textures, Some(&scene.images)),
        area_light,
        Batch {
            bakes: true,
            unowned: false,
            arrived: false,
        },
    );
    let mut spawned_nodes: Vec<Vec<Entity>> = Vec::with_capacity(scene.models.len() - stage_base);
    for (offset, placed) in scene.models[stage_base..].iter().enumerate() {
        let model_idx = stage_base + offset;
        let (root, nodes) = spawner.placed(
            commands,
            (placed, model_idx, false),
            (scene_root, &spawned_nodes, stage_base),
        );
        // Only record top-level roots (hooked children are despawned recursively with their parent).
        if placed.hook.is_none() {
            char_state.char_entities.push(root);
        }
        spawned_nodes.push(nodes);
    }
    spawner.animate();
    let _ = lives;

    char_state.body_model_idx = Some(body_idx);
    char_state.head_model_idx = head_idx;
    char_state.stats = compute_stats(
        &scene.models[stage_base..],
        Some(body_local),
        head_idx.map(|h| h - stage_base),
        &scene.textures,
        &char_state.lod_override,
    );
    char_state.speech = None;
    char_state.initial_entities_bound = true;
    Ok("tier2_character")
}

/// System: binds initial character root entities after `spawn_scene` runs on startup.
pub(crate) fn bind_initial_entities(
    mut char_state: ResMut<CharacterState>,
    models: Query<(Entity, &SceneModel)>,
    scene: Option<Res<SceneContent>>,
) {
    if char_state.initial_entities_bound {
        return;
    }
    let Some(scene) = scene else { return };
    let stage_base = char_state.stage_model_count;
    let mut found = Vec::new();
    for (entity, model) in &models {
        if model.index >= stage_base
            && scene
                .0
                .models
                .get(model.index)
                .is_some_and(|p| p.hook.is_none())
        {
            found.push(entity);
        }
    }
    if !found.is_empty() {
        char_state.char_entities = found;
        char_state.initial_entities_bound = true;
    }
}

/// System: builds the stage again when another area, light set or side by side
/// view was asked for. It runs before `Update`, where the scene's models are
/// spawned, so no system sees the new scene beside the models of the old one.
/// Such a system pairs models with their effects by number. It gave the
/// effects of the new area to the nodes of the old one, and Studio closed.
pub(crate) fn change_stage(
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    mut char_state: ResMut<CharacterState>,
) {
    if !matches!(char_state.pending_reload, Some(PendingAction::FullStage)) {
        return;
    }
    let Some(install) = state.setup.install.clone() else {
        return;
    };
    let cs = &mut *char_state;
    cs.pending_reload = None;
    let started = Instant::now();
    if let Ok(fresh) = install.remount_resolver(&state.setup.resolver, true) {
        state.setup.resolver = fresh;
    }
    match build_character_scene(&state.setup.resolver, &install, cs, state.light_view) {
        Ok(new_scene) => {
            commands.insert_resource(SceneContent(Box::new(new_scene)));
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            state.reload_generation += 1;
            state.last_reload_ms = ms;
            state.last_reload_tier = "tier3_full_stage".into();
            state.reload_error = None;
            cs.reload_history_ms
                .push((state.reload_generation, "tier3_full_stage", ms));
            info!(target: "studio", "hot-reload [tier3_full_stage] in {:.1} ms", ms);
        }
        Err(why) => {
            state.reload_error = Some(why.clone());
            state.say(format!("Stage rebuild failed: {why}"));
        }
    }
}

/// System: polls the live asset watcher and executes Tier-0 / Tier-1 / Tier-2
/// hot-reload (or full stage rebuild when stage/lights changed) with exact
/// millisecond timing and safe error retention.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tick_hot_reload(
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    mut char_state: Option<ResMut<CharacterState>>,
    mut watcher: Option<ResMut<AssetWatcher>>,
    mut content: Option<ResMut<SceneContent>>,
    roots: Query<Entity, With<SceneRoot>>,
    mut lives: ResMut<LiveBlades>,
    mut models_param: StaticSystemParam<<Hub as RenderHub>::Models>,
    scene_models: Query<(Entity, &SceneModel)>,
    mut animators: Query<&mut Animator>,
) {
    // `change_stage` builds a new stage at the start of the next frame.
    if (char_state.as_deref())
        .is_some_and(|cs| matches!(cs.pending_reload, Some(PendingAction::FullStage)))
    {
        return;
    }
    // Poll filesystem watcher (non-blocking).
    let watched_change = watcher.as_deref_mut().and_then(AssetWatcher::poll);

    // Determine whether we have work to run this frame.
    let pending = if let Some(cs) = char_state.as_deref_mut() {
        if let Some(action) = cs.pending_reload.take() {
            Some(action)
        } else {
            watched_change.map(|c| PendingAction::Assets(Some(c)))
        }
    } else if let Some(change) = watched_change {
        // Level editor mode with `--watch`: remount mods + evict caches + full redraw.
        let started = Instant::now();
        let all_paths = change.all_paths();
        kjk_game::viewer::forget(&all_paths);
        if let Some(install) = state.setup.install.as_ref() {
            match install.remount_resolver(&state.setup.resolver, change.touches_tables()) {
                Ok(fresh) => {
                    state.setup.resolver = fresh;
                    if let Ok(mut kept) = state.install_templates.lock() {
                        kept.clear();
                    }
                    state.force_redraw = true;
                    state.reload_generation += 1;
                    state.last_reload_ms = started.elapsed().as_secs_f64() * 1000.0;
                    state.last_reload_tier = "level_redraw".into();
                    state.reload_error = None;
                }
                Err(why) => {
                    state.reload_error = Some(why.clone());
                    state.say(format!("Hot-reload failed: {why}"));
                }
            }
        }
        return;
    } else {
        None
    };

    // Also handle manual `reload` in level-editor mode (when `char_state` is None).
    if char_state.is_none() {
        if state.manual_reload_requested {
            state.manual_reload_requested = false;
            let started = Instant::now();
            if let Some(w) = watcher.as_deref_mut() {
                let change = w.force_scan();
                let paths = change.all_paths();
                if paths.is_empty() {
                    kjk_game::viewer::forget_all();
                } else {
                    kjk_game::viewer::forget(&paths);
                }
            } else {
                kjk_game::viewer::forget_all();
            }
            if let Some(install) = state.setup.install.as_ref() {
                match install.remount_resolver(&state.setup.resolver, true) {
                    Ok(fresh) => {
                        state.setup.resolver = fresh;
                        if let Ok(mut kept) = state.install_templates.lock() {
                            kept.clear();
                        }
                        state.force_redraw = true;
                        state.reload_generation += 1;
                        state.last_reload_ms = started.elapsed().as_secs_f64() * 1000.0;
                        state.last_reload_tier = "level_redraw".into();
                        state.reload_error = None;
                    }
                    Err(why) => {
                        state.reload_error = Some(why.clone());
                        state.say(format!("Reload failed: {why}"));
                    }
                }
            }
        }
        return;
    }

    let Some(cs) = char_state.as_deref_mut() else {
        return;
    };
    let action = if let Some(action) = pending {
        action
    } else if state.manual_reload_requested {
        state.manual_reload_requested = false;
        let scanned = watcher.as_deref_mut().map(AssetWatcher::force_scan);
        PendingAction::Assets(scanned.filter(|c| !c.is_empty()))
    } else {
        return;
    };

    let started = Instant::now();
    let Some(install) = state.setup.install.clone() else {
        return;
    };

    match action {
        // `change_stage` takes it.
        PendingAction::FullStage => {}
        PendingAction::CharacterLod => {
            let Some(scene_root) = roots.iter().next() else {
                return;
            };
            let Some(mut content) = content else { return };
            let scene = &mut *content.bypass_change_detection().0;
            let models_dyn = <Hub as RenderHub>::Models::models(&mut models_param);
            // Mark every character texture (and companion map) dirty so
            // `textures_incremental` reloads and re-caps them under the new
            // `display.texture_detail` tier and swaps GPU images in place.
            let mut dirty_stems: BTreeSet<String> = BTreeSet::new();
            let mut stale_keys: Vec<String> = Vec::new();
            for key in scene.textures.keys() {
                if is_studio_procedural_texture(key) {
                    continue;
                }
                let lower = key.to_ascii_lowercase();
                if let Some((base, suffix)) = lower.split_once(".kjk_") {
                    dirty_stems.insert(format!("{base}_{suffix}"));
                    stale_keys.push(key.clone());
                } else {
                    dirty_stems.insert(lower.clone());
                    for sfx in ["_n", "_rm", "_e", "_h", "_w"] {
                        dirty_stems.insert(format!("{lower}{sfx}"));
                    }
                    stale_keys.push(key.clone());
                }
            }
            for placed in &scene.models[cs.stage_model_count.min(scene.models.len())..] {
                for mesh in &placed.ir.meshes {
                    if let Some(tex) = &mesh.texture {
                        let lower = tex.to_ascii_lowercase();
                        dirty_stems.insert(lower.clone());
                        for sfx in ["_n", "_rm", "_e", "_h", "_w"] {
                            dirty_stems.insert(format!("{lower}{sfx}"));
                        }
                    }
                }
            }
            for key in stale_keys {
                scene.textures.remove(&key);
            }
            match run_tier2_character_respawn(
                &mut commands,
                &state.setup.resolver,
                &install,
                cs,
                scene,
                scene_root,
                models_dyn,
                &mut lives,
                &scene_models,
                &dirty_stems,
            ) {
                Ok(tier) => {
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    state.reload_generation += 1;
                    state.last_reload_ms = ms;
                    state.last_reload_tier = tier.into();
                    state.reload_error = None;
                    cs.reload_history_ms
                        .push((state.reload_generation, tier, ms));
                    info!(target: "studio", "LOD switch [{} / {tier}] in {:.1} ms", cs.lod_override, ms);
                }
                Err(why) => {
                    state.reload_error = Some(why.clone());
                    state.say(format!("Character LOD switch failed: {why}"));
                }
            }
        }
        PendingAction::CharacterOnly => {
            let Some(scene_root) = roots.iter().next() else {
                return;
            };
            let Some(mut content) = content else { return };
            let scene = &mut *content.bypass_change_detection().0;
            let models_dyn = <Hub as RenderHub>::Models::models(&mut models_param);
            let empty = BTreeSet::new();
            match run_tier2_character_respawn(
                &mut commands,
                &state.setup.resolver,
                &install,
                cs,
                scene,
                scene_root,
                models_dyn,
                &mut lives,
                &scene_models,
                &empty,
            ) {
                Ok(tier) => {
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    state.reload_generation += 1;
                    state.last_reload_ms = ms;
                    state.last_reload_tier = tier.into();
                    state.reload_error = None;
                    cs.reload_history_ms
                        .push((state.reload_generation, tier, ms));
                    info!(target: "studio", "hot-reload [{tier}] in {:.1} ms", ms);
                }
                Err(why) => {
                    state.reload_error = Some(why.clone());
                    state.say(format!("Character update failed: {why}"));
                }
            }
        }
        PendingAction::Assets(maybe_change) => {
            // Collect changed paths & evict caches.
            let (all_paths, touches_tables, is_tier1, is_toml_only, modified_paths) =
                match maybe_change {
                    Some(ref change) => (
                        change.all_paths(),
                        change.touches_tables(),
                        change.is_in_place_texture_edit(),
                        change.is_model_toml_only(),
                        change.modified.clone(),
                    ),
                    None => {
                        // Manual `reload` with no watcher diff (e.g. same-tick overwrite in test):
                        // evict all viewer caches so fresh bytes are always read.
                        kjk_game::viewer::forget_all();
                        (Vec::new(), true, false, false, Vec::new())
                    }
                };
            if !all_paths.is_empty() {
                kjk_game::viewer::forget(&all_paths);
            }
            match install.remount_resolver(&state.setup.resolver, touches_tables) {
                Ok(fresh) => {
                    state.setup.resolver = fresh;
                    if let Ok(mut kept) = state.install_templates.lock() {
                        kept.clear();
                    }
                }
                Err(why) => {
                    state.reload_error = Some(why.clone());
                    state.say(format!("Mod remount failed: {why}"));
                    return;
                }
            }

            // Tier 0: ONLY `models/*.toml` or `models/*.kjkface` changed -> update the
            // eyelid/speech config and the face file live (< 2 ms)!
            if is_toml_only
                && let Some(ref mut content) = content
                && let Some(head_idx) = cs.head_model_idx
                && let Some(head_placed) = content.0.models.get(head_idx)
            {
                let head_name = head_placed.ir.name.clone();
                let model_cfg = kjk_game::model_file::load(&state.setup.resolver, &head_name);
                cs.head_rigid.lids = model_cfg.as_ref().and_then(|c| c.eyelids).or_else(|| {
                    cs.eyelid_override
                        .and_then(|(g, m)| kjk_game::model_file::LidGain::new(g, m))
                });
                if let Some(body_idx) = cs.body_model_idx
                    && let Some(body_clip) =
                        content.0.models.get(body_idx).and_then(|m| m.clip.clone())
                {
                    let head_clip = kjk_game::model_file::lids(
                        &kjk_game::viewer::held_at_rest(
                            &body_clip,
                            cs.head_rigid.rest_turns.as_deref(),
                        ),
                        &head_placed.ir,
                        cs.head_rigid.lids,
                    );
                    for (entity, sm) in &scene_models {
                        if sm.index == head_idx
                            && let Some(new_anim) =
                                kjk_game::scene::animator(head_placed, &head_clip, &sm.nodes)
                            && let Ok(mut anim) = animators.get_mut(entity)
                        {
                            *anim = new_anim;
                        }
                    }
                }
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                // The face file and the settings beside it (`face_cmd::tick`).
                cs.face.reload = true;
                state.reload_generation += 1;
                state.last_reload_ms = ms;
                state.last_reload_tier = "tier0_toml".into();
                state.reload_error = None;
                cs.reload_history_ms
                    .push((state.reload_generation, "tier0_toml", ms));
                info!(target: "studio", "hot-reload [tier0_toml] in {:.1} ms", ms);
                return;
            }

            let Some(scene_root) = roots.iter().next() else {
                return;
            };
            let Some(mut content) = content else { return };
            let scene = &mut *content.bypass_change_detection().0;
            let models_dyn = <Hub as RenderHub>::Models::models(&mut models_param);

            // Tier 1: Existing `.tpc`/`.tga` edit -> in-place GPU pixel swap!
            if is_tier1 {
                let images = models_dyn.images();
                match try_tier1_texture_reload(
                    &state.setup.resolver,
                    &modified_paths,
                    scene,
                    images,
                ) {
                    Ok(Some(_count)) => {
                        cs.creator.textures_read(|name| {
                            (modified_paths.iter())
                                .filter_map(|path| path.file_stem()?.to_str())
                                .any(|stem| stem.to_ascii_lowercase().starts_with(name))
                        });
                        let ms = started.elapsed().as_secs_f64() * 1000.0;
                        state.reload_generation += 1;
                        state.last_reload_ms = ms;
                        state.last_reload_tier = "tier1_texture".into();
                        state.reload_error = None;
                        cs.reload_history_ms
                            .push((state.reload_generation, "tier1_texture", ms));
                        info!(target: "studio", "hot-reload [tier1_texture] in {:.1} ms", ms);
                        return;
                    }
                    Ok(None) => {
                        // Escalate cleanly to Tier 2.
                    }
                    Err(why) => {
                        state.reload_error = Some(why.clone());
                        state.say(format!("Texture hot-reload failed: {why}"));
                        return;
                    }
                }
            }

            // Tier 2: `.mdl`/`.mdx`, new companion map, `.txi`, `.2da`, or manual reload.
            let mut dirty_stems: BTreeSet<String> = all_paths
                .iter()
                .filter_map(|p| p.file_stem()?.to_str().map(str::to_ascii_lowercase))
                .collect();
            // Manual reload with empty diff marks currently loaded character textures dirty.
            if all_paths.is_empty() {
                for placed in &scene.models[cs.stage_model_count..] {
                    for mesh in &placed.ir.meshes {
                        if let Some(tex) = &mesh.texture {
                            let lower = tex.to_ascii_lowercase();
                            dirty_stems.insert(lower.clone());
                            for suffix in ["_n", "_rm", "_h", "_g", "_w"] {
                                dirty_stems.insert(format!("{lower}{suffix}"));
                            }
                        }
                    }
                }
            }
            match run_tier2_character_respawn(
                &mut commands,
                &state.setup.resolver,
                &install,
                cs,
                scene,
                scene_root,
                models_dyn,
                &mut lives,
                &scene_models,
                &dirty_stems,
            ) {
                Ok(tier) => {
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    state.reload_generation += 1;
                    state.last_reload_ms = ms;
                    state.last_reload_tier = tier.into();
                    state.reload_error = None;
                    cs.reload_history_ms
                        .push((state.reload_generation, tier, ms));
                    info!(target: "studio", "hot-reload [{tier}] in {:.1} ms", ms);
                }
                Err(why) => {
                    state.reload_error = Some(why.clone());
                    state.say(format!(
                        "Hot-reload failed (kept previous character): {why}"
                    ));
                }
            }
        }
    }
}

/// Switches the active animation clip in-place (ZERO scene rebuild!) on both
/// body and head `Animator`s, respecting `head_rigid` rest protection and
/// `model_file::lids` eyelid gain.
pub(crate) fn apply_clip_live(
    commands: &mut Commands,
    resolver: &Resolver,
    cs: &mut CharacterState,
    clip_name: &str,
    scene: &mut LoadedScene,
    scene_models: &Query<(Entity, &SceneModel)>,
    transforms: &mut Query<&mut Transform>,
) -> Result<String, String> {
    let Some(body_idx) = cs.body_model_idx else {
        return Err("no character body loaded".into());
    };
    let body_placed = scene
        .models
        .get(body_idx)
        .ok_or("body model missing from scene")?
        .clone();
    if clip_name.eq_ignore_ascii_case("rest") {
        for (entity, sm) in scene_models {
            if sm.index >= cs.stage_model_count {
                commands.entity(entity).remove::<Animator>();
                if let Some(placed) = scene.models.get(sm.index) {
                    for (node, &ent) in placed.ir.nodes.iter().zip(&sm.nodes) {
                        if let Ok(mut tr) = transforms.get_mut(ent) {
                            tr.translation = Vec3::from_array(node.translation);
                            let [x, y, z, w] = node.rotation;
                            tr.rotation = Quat::from_xyzw(x, y, z, w);
                        }
                    }
                }
            }
        }
        if let Some(m) = scene.models.get_mut(body_idx) {
            m.clip = None;
        }
        if let Some(head_idx) = cs.head_model_idx
            && let Some(m) = scene.models.get_mut(head_idx)
        {
            m.clip = None;
        }
        cs.active_clip = Some("rest".into());
        cs.active_clip_len = 0.0;
        cs.spec.clip = Some("rest".into());
        cs.mpfb.live.phys_reset_requested = true;
        return Ok("ok: Rest / Bind Pose [rest]".into());
    }
    let mut cache = BTreeMap::new();
    let mut is_ja = false;
    let chosen = if anim_catalog::is_ja_clip_id(clip_name) {
        is_ja = true;
        resolve_ja_clip_cached(cs, &body_placed.ir, resolver, clip_name)?
    } else if let Some(found) =
        kjk_game::viewer::clip(&mut cache, resolver, cs.game, &body_placed.ir, clip_name)?
    {
        found
    } else if cs.ja_available {
        is_ja = true;
        resolve_ja_clip_cached(cs, &body_placed.ir, resolver, clip_name)?
    } else {
        return Err(format!("clip '{clip_name}' not found in supermodel chain"));
    };
    let length = chosen.length;
    if let Some(m) = scene.models.get_mut(body_idx) {
        m.clip = Some(Arc::clone(&chosen));
    }
    for (entity, sm) in scene_models {
        if sm.index == body_idx
            && let Some(anim) = kjk_game::scene::animator(&body_placed, &chosen, &sm.nodes)
        {
            commands.entity(entity).insert(anim);
        }
    }
    if let Some(head_idx) = cs.head_model_idx
        && let Some(head_placed) = scene.models.get(head_idx).cloned()
    {
        let lids = cs
            .eyelid_override
            .and_then(|(gain, max_deg)| kjk_game::model_file::LidGain::new(gain, max_deg))
            .or(cs.head_rigid.lids);
        let held = kjk_game::viewer::held_at_rest(&chosen, cs.head_rigid.rest_turns.as_deref());
        let head_clip = kjk_game::model_file::lids(&held, &head_placed.ir, lids);
        if let Some(m) = scene.models.get_mut(head_idx) {
            m.clip = Some(Arc::clone(&head_clip));
        }
        for (entity, sm) in scene_models {
            if sm.index == head_idx {
                if let Some(anim) = kjk_game::scene::animator(&head_placed, &head_clip, &sm.nodes) {
                    commands.entity(entity).insert(anim);
                } else {
                    // Clip has no facial tracks (e.g. retargeted JA combat clip):
                    // clear any previous head Animator so eyes/jaw return to rest.
                    commands.entity(entity).remove::<Animator>();
                    for (node, &ent) in head_placed.ir.nodes.iter().zip(&sm.nodes) {
                        if let Ok(mut tr) = transforms.get_mut(ent) {
                            tr.translation = Vec3::from_array(node.translation);
                            let [x, y, z, w] = node.rotation;
                            tr.rotation = Quat::from_xyzw(x, y, z, w);
                        }
                    }
                }
            }
        }
    }
    if let Some(meta) = cs
        .clip_catalog
        .iter_mut()
        .find(|m| m.id.eq_ignore_ascii_case(clip_name))
    {
        meta.length_s = length;
    }
    cs.active_clip = Some(clip_name.to_string());
    cs.active_clip_len = length;
    if !is_ja {
        cs.spec.clip = Some(clip_name.to_string());
    }
    cs.mpfb.live.phys_reset_requested = true;
    let title = cs.active_clip_title();
    Ok(format!("ok: {title} [{clip_name}] ({length:.2} s)"))
}

fn resolve_ja_clip_cached(
    cs: &mut CharacterState,
    body: &ModelIr,
    resolver: &Resolver,
    clip_name: &str,
) -> Result<Arc<asset_odyssey::anim::AnimationIr>, String> {
    let key = (
        body.name.to_ascii_lowercase(),
        clip_name.to_ascii_uppercase(),
    );
    if let Some(cached) = cs.ja_clip_cache.get(&key) {
        return Ok(Arc::clone(cached));
    }
    let game = cs.game;
    let (clip, keys) = {
        let rig = cs.ensure_ja_rig()?;
        rig.retarget_clip(body, resolver, game, clip_name)?
    };
    cs.ja_keys.insert(key.clone(), keys);
    cs.ja_clip_cache.insert(key, Arc::clone(&clip));
    Ok(clip)
}

/// Starts or updates a live `.lip` + `.wav` speech preview on the character's
/// head (Phase 3), honoring `models/<head>.toml` `[speech]` coarticulation.
pub(crate) fn start_speech_preview(
    resolver: &Resolver,
    cs: &mut CharacterState,
    vo_resref: &str,
    at_seconds: Option<f32>,
    scene: &LoadedScene,
    scene_models: &Query<(Entity, &SceneModel)>,
) -> Result<String, String> {
    let lip_bytes = resolver
        .read(vo_resref, ResType::LIP)
        .ok_or_else(|| format!("no {vo_resref}.lip found in install/mods"))?;
    let lip =
        fmt_odyssey::lip::Lip::parse(&lip_bytes).map_err(|e| format!("{vo_resref}.lip: {e}"))?;
    let envelope = resolver
        .voice(vo_resref)
        .and_then(|loc| loc.read().ok())
        .or_else(|| resolver.read(vo_resref, ResType::WAV))
        .and_then(|bytes| kjk_game::speech::envelope_from_kotor_wav(&bytes));

    let mouth_idx = cs
        .head_model_idx
        .or(cs.body_model_idx)
        .ok_or("no character loaded")?;
    let placed = scene.models.get(mouth_idx).ok_or("head model missing")?;
    let nodes = &scene_models
        .iter()
        .find(|(_, sm)| sm.index == mouth_idx)
        .ok_or("head entity not spawned yet")?
        .1
        .nodes;
    // A head whose face file has mouth shapes speaks with them, not with the
    // `talk` clip (`face_cmd::tick`).
    let own_shapes = (placed.ir.face.as_ref()).is_some_and(|face| face.file.viseme(0).is_some());
    let (talk_animator, rig) = if own_shapes {
        (None, None)
    } else {
        let mut cache = BTreeMap::new();
        let talk_clip = kjk_game::viewer::clip(&mut cache, resolver, cs.game, &placed.ir, "talk")?
            .ok_or_else(|| format!("no `talk` clip found on {}", placed.ir.name))?;
        (
            kjk_game::scene::animator(placed, &talk_clip, nodes),
            kjk_game::speech::Rig::bind(&placed.ir, nodes, &talk_clip),
        )
    };
    let coarticulation = own_shapes
        || kjk_game::model_file::load(resolver, &placed.ir.name).is_some_and(|cfg| cfg.speech);
    let duration = lip.length;
    let take = own_shapes
        .then(|| kjk_game::face_rig::line_take(resolver, vo_resref))
        .flatten();
    let performed = if take.is_some() {
        ", with its performance"
    } else {
        ""
    };
    cs.speech = Some(SpeechPreview {
        vo_resref: vo_resref.to_string(),
        lip,
        envelope,
        take,
        time: at_seconds.unwrap_or(0.0),
        playing: at_seconds.is_none(),
        coarticulation,
        talk_animator,
        rig,
    });
    Ok(format!(
        "ok: speaking {vo_resref} ({duration:.2} s, coarticulation={}{performed})",
        if coarticulation { "on" } else { "off" }
    ))
}

/// System: advances live speech preview (`speech::Rig` or raw `talk` clip) and
/// root-motion physics test impulses (`spin`/`hop`/`shake`) + wind.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tick_character_motion(
    time: Res<Time>,
    mut cs: ResMut<CharacterState>,
    mut anim_time: ResMut<console::AnimationTime>,
    mut wind: Option<ResMut<kjk_game::wind::Wind>>,
    mut transforms: Query<&mut Transform>,
) {
    let dt = time.delta_secs();

    // Drive clip playback via a monotonic clip-local clock so switching clips,
    // scrubbing, slow-motion speed changes, and Showcase Reel transitions are
    // 100% phase-exact with zero frame jumps.
    if cs.clip_playing {
        let delta_anim = (dt * cs.clip_speed).max(0.0);
        cs.clip_time = (cs.clip_time + delta_anim).max(0.0);
        if cs.reel.active && !cs.reel.steps.is_empty() && cs.pending_reel_clip.is_none() {
            cs.reel.step_elapsed_s += delta_anim;
            if let Some(step) = cs.reel.current_step()
                && cs.reel.step_elapsed_s >= step.dwell_anim_s
            {
                cs.reel.index = (cs.reel.index + 1) % cs.reel.steps.len();
                cs.reel.step_elapsed_s = 0.0;
                if let Some(next) = cs.reel.current_step() {
                    cs.pending_reel_clip = Some(next.clip_id.clone());
                }
            }
        }
    }
    anim_time.0 = Some(cs.clip_time.max(0.0));

    // Apply virtual wind if configured.
    if let Some(ref mut wind) = wind
        && cs.wind_x.abs() > 1e-4
    {
        wind.set_steady(Vec3::new(cs.wind_x, 0.0, 0.0));
    }

    // Apply root-motion physics impulse (spin / hop / shake) so artists can
    // stress-test dangly hair & cloth flaps on the spot!
    let base_at = Vec3::from_array(cs.at);
    let base_rot = Quat::from_rotation_z((cs.yaw_deg - 90.0).to_radians());
    if let Some(mut imp) = cs.impulse.take() {
        imp.elapsed += dt;
        let t = (imp.elapsed / imp.duration).clamp(0.0, 1.0);
        let (offset, extra_yaw) = match imp.kind {
            ImpulseKind::Spin => (Vec3::ZERO, t * std::f32::consts::TAU),
            ImpulseKind::Hop => {
                let z = (t * std::f32::consts::PI).sin() * 0.55;
                (Vec3::new(0.0, 0.0, z), 0.0)
            }
            ImpulseKind::Shake => {
                let x = (t * std::f32::consts::TAU * 3.0).sin() * 0.28 * (1.0 - t);
                let yaw = (t * std::f32::consts::TAU * 3.0).cos() * 0.35 * (1.0 - t);
                (Vec3::new(x, 0.0, 0.0), yaw)
            }
        };
        if imp.elapsed >= imp.duration {
            for &root in &cs.char_entities {
                if let Ok(mut tr) = transforms.get_mut(root) {
                    tr.translation = base_at;
                    tr.rotation = base_rot;
                }
            }
        } else {
            for &root in &cs.char_entities {
                if let Ok(mut tr) = transforms.get_mut(root) {
                    tr.translation = base_at + offset;
                    tr.rotation = Quat::from_rotation_z(extra_yaw) * base_rot;
                }
            }
            cs.impulse = Some(imp);
        }
    }

    // Pose live `.lip` + `.wav` speech preview on top of the head.
    if let Some(ref mut speech) = cs.speech {
        if speech.playing && speech.lip.length > 0.0 {
            speech.time = (speech.time + dt) % speech.lip.length.max(0.01);
        }
        if speech.coarticulation
            && let Some(ref rig) = speech.rig
        {
            rig.pose(
                &speech.lip,
                speech.time,
                speech.envelope.as_ref(),
                &mut transforms,
            );
        } else if let Some(ref anim) = speech.talk_animator {
            let (a, b, blend) = speech.lip.shapes_at(speech.time);
            let frame_s = (f32::from(a) * (1.0 - blend) + f32::from(b) * blend) / 30.0;
            anim.pose(frame_s, &mut transforms);
        }
    }
}

/// Computes live world-space skinning matrices (`joint_global * inverse_bind`)
/// matching `game_render::spawn` so CPU diagnostic overlays (Wireframe, Dangly)
/// deform identically to the GPU-skinned character!
fn live_skin_matrices(
    mesh: &asset_odyssey::model::MeshIr,
    sm: &SceneModel,
    globals: &Query<&GlobalTransform>,
) -> Option<Vec<Mat4>> {
    let skin = mesh.skin.as_ref()?;
    let mats = skin
        .joints
        .iter()
        .zip(&skin.inverse_binds)
        .map(|(&joint_idx, inv_bind)| {
            let joint_world = sm
                .nodes
                .get(joint_idx)
                .and_then(|&ent| globals.get(ent).ok())
                .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix);
            joint_world * kjk_game::scene::to_mat4(inv_bind)
        })
        .collect();
    Some(mats)
}

#[inline]
fn live_vertex_world(
    mesh: &asset_odyssey::model::MeshIr,
    v_idx: usize,
    gt: &GlobalTransform,
    skin_mats: Option<&[Mat4]>,
) -> Vec3 {
    let p = Vec3::from_array(mesh.positions[v_idx]);
    if let (Some(skin), Some(mats)) = (&mesh.skin, skin_mats)
        && let (Some(joints), Some(weights)) = (
            skin.vertex_joints.get(v_idx),
            skin.vertex_weights.get(v_idx),
        )
    {
        let mut out = Vec3::ZERO;
        let mut total_w = 0.0_f32;
        for (&j, &w) in joints.iter().zip(weights) {
            if w > 0.0
                && let Some(mat) = mats.get(j as usize)
            {
                out += mat.transform_point3(p) * w;
                total_w += w;
            }
        }
        if total_w > 1e-4 {
            return out / total_w;
        }
    }
    gt.transform_point(p)
}

/// Builds accurate world-space (Bevy Y-up) shadow capsules for a placed character
/// model from its live skeleton bone transforms, falling back cleanly to 3 vertical
/// torso/leg/head capsules covering `0.0..1.85 m` around the root if bone names differ.
fn build_character_capsules(
    placed: &Placed,
    sm: &SceneModel,
    root_gt: &GlobalTransform,
    globals: &Query<&GlobalTransform>,
) -> Vec<(Vec3, Vec3, f32)> {
    let find_bone = |names: &[&str]| -> Option<Vec3> {
        for &wanted in names {
            if let Some((idx, _)) = placed
                .ir
                .nodes
                .iter()
                .enumerate()
                .find(|(_, n)| n.name.eq_ignore_ascii_case(wanted))
                && let Some(&ent) = sm.nodes.get(idx)
                && let Ok(gt) = globals.get(ent)
            {
                return Some(gt.translation());
            }
        }
        None
    };

    let pelvis = find_bone(&["pelvis_g", "pelvis"]);
    let torso = find_bone(&["torso_g", "torso"]);
    let chest = find_bone(&["torsoupr_g", "torsoupr", "chest_g", "chest"]);
    let neck = find_bone(&["neck_g", "neck", "headhook"]);
    let head = find_bone(&["head_g", "head", "headhook"]);
    let lthigh = find_bone(&["lthigh_g", "lthigh"]);
    let rthigh = find_bone(&["rthigh_g", "rthigh"]);
    let lshin = find_bone(&["lshin_g", "lshin"]);
    let rshin = find_bone(&["rshin_g", "rshin"]);
    let lfoot = find_bone(&["lfoot_g", "lfoot"]);
    let rfoot = find_bone(&["rfoot_g", "rfoot"]);
    let lbicep = find_bone(&["lbicep_g", "lbicep"]);
    let rbicep = find_bone(&["rbicep_g", "rbicep"]);
    let lforearm = find_bone(&["lforearm_g", "lforearm"]);
    let rforearm = find_bone(&["rforearm_g", "rforearm"]);
    let lhand = find_bone(&["lhand_g", "lhand"]);
    let rhand = find_bone(&["rhand_g", "rhand"]);

    let scale = root_gt.affine().matrix3.x_axis.length().max(0.01);
    let mut capsules: Vec<(Vec3, Vec3, f32)> = Vec::with_capacity(14);
    let push_seg =
        |out: &mut Vec<(Vec3, Vec3, f32)>, a: Option<Vec3>, b: Option<Vec3>, radius: f32| {
            if let (Some(a), Some(b)) = (a, b) {
                out.push((a, b, radius * scale));
            }
        };

    // Core spine: pelvis, abdomen, upper chest, and head.
    if let (Some(lt), Some(rt)) = (lthigh, rthigh) {
        capsules.push((lt, rt, 0.125 * scale));
    } else if let Some(p) = pelvis {
        capsules.push((
            p - Vec3::Y * (0.04 * scale),
            p + Vec3::Y * (0.08 * scale),
            0.14 * scale,
        ));
    }
    push_seg(&mut capsules, pelvis.or(torso), chest.or(torso), 0.135);
    if let (Some(lb), Some(rb)) = (lbicep, rbicep) {
        capsules.push((lb, rb, 0.125 * scale));
    } else {
        push_seg(&mut capsules, chest.or(torso), neck, 0.135);
    }
    if let Some(h) = head {
        // `headhook` sits at the base of the neck/jaw; extend upward in Bevy +Y to crown.
        capsules.push((
            h + Vec3::Y * (0.04 * scale),
            h + Vec3::Y * (0.21 * scale),
            0.115 * scale,
        ));
    }

    // Arms.
    push_seg(&mut capsules, lbicep, lforearm, 0.065);
    push_seg(&mut capsules, lforearm, lhand, 0.055);
    push_seg(&mut capsules, rbicep, rforearm, 0.065);
    push_seg(&mut capsules, rforearm, rhand, 0.055);

    // Legs.
    push_seg(&mut capsules, lthigh, lshin, 0.085);
    push_seg(&mut capsules, lshin, lfoot, 0.068);
    push_seg(&mut capsules, rthigh, rshin, 0.085);
    push_seg(&mut capsules, rshin, rfoot, 0.068);

    if capsules.len() < 3 {
        // Non-humanoid / custom skeleton fallback: 3 vertical capsules covering 0.0..1.85 m.
        capsules.clear();
        let base = root_gt.translation();
        capsules.push((
            base + Vec3::Y * (0.12 * scale),
            base + Vec3::Y * (0.86 * scale),
            0.20 * scale,
        ));
        capsules.push((
            base + Vec3::Y * (0.86 * scale),
            base + Vec3::Y * (1.48 * scale),
            0.22 * scale,
        ));
        capsules.push((
            base + Vec3::Y * (1.52 * scale),
            base + Vec3::Y * (1.74 * scale),
            0.12 * scale,
        ));
    }
    capsules
}

/// System: populates `kjk_game::shadows::Casters` in Character Preview Mode so
/// hardware ray-traced self-shadowing (`Ultra`), shadow tiles (`High`), and floor
/// cast shadows include both body and hooked head/equipment meshes.
///
/// Hooked attachments (head, headgear, weapons) inherit their root body's `model`
/// index as their `MeshTag` (`OWNER_TAG`) in `game_render::spawn::Spawner::model`,
/// so registering each unhooked character root `sm.index` includes every body and
/// hooked head mesh in `ModelMeshes` / `ShadowTiles` / `RayStructures` BLAS builds.
pub(crate) fn sync_character_shadow_casters(
    cs: Res<CharacterState>,
    scene: Option<Res<SceneContent>>,
    scene_models: Query<(Entity, &SceneModel, &GlobalTransform, &InheritedVisibility)>,
    globals: Query<&GlobalTransform>,
    mut casters: ResMut<kjk_game::shadows::Casters>,
) {
    casters.bodies.clear();
    casters.sight = None;
    let Some(scene) = scene else { return };
    let stage_base = cs.stage_model_count;
    for (root, sm, root_gt, shown) in &scene_models {
        if sm.index < stage_base || !shown.get() {
            continue;
        }
        let Some(placed) = scene.0.models.get(sm.index) else {
            continue;
        };
        if placed.hook.is_some() {
            continue;
        }
        let capsules = build_character_capsules(placed, sm, root_gt, &globals);
        casters.bodies.push(kjk_game::shadows::Caster {
            root,
            model: sm.index,
            capsules,
            limb: false,
        });
    }
}

/// System: keeps `kjk_game::render_options::CharacterLookDev` synced with
/// `CharacterState` every frame, and keeps Character Preview XeGTAO enabled after
/// `VisualSettingsPlugin`'s `follow_area_without_settings` resets defaults on
/// `SceneContent` changes.
pub(crate) fn sync_character_lookdev(
    cs: Res<CharacterState>,
    mut lookdev: ResMut<kjk_game::render_options::CharacterLookDev>,
    mut visual: Option<ResMut<kjk_game::visual_settings::VisualSettings>>,
    mut ao: Option<ResMut<kjk_game::ambient_occlusion::AmbientOcclusion>>,
) {
    let target = kjk_game::render_options::CharacterLookDev {
        self_shadow: cs.self_shadow,
        studio_ibl: cs.studio_ibl && cs.stage.eq_ignore_ascii_case("neutral"),
        debug_mode: match cs.debug {
            DebugMode::Shader(id, _) => id,
            _ => 0,
        },
    };
    if *lookdev != target {
        *lookdev = target;
    }
    let wanted_ao = kjk_game::visual_settings::EnvOverrides::global()
        .ao_quality
        .unwrap_or(kjk_game::ambient_occlusion::AmbientOcclusion::High);
    if let Some(ref mut v) = visual
        && v.ao_quality != wanted_ao
    {
        v.ao_quality = wanted_ao;
    }
    if let Some(ref mut a) = ao
        && **a != wanted_ao
    {
        **a = wanted_ao;
    }
}

/// Updates the default gizmo depth bias so `Bones`, `Dangly` and the guide of
/// the loose cloth draw on top of geometry while `Wireframe` respects depth. Kept separate
/// from `draw_character_debug` because `Gizmos` internally reads
/// `Res<GizmoConfigStore>`.
pub(crate) fn sync_debug_gizmo_config(
    cs: Res<CharacterState>,
    mut gizmo_config: ResMut<GizmoConfigStore>,
) {
    let (config, _) = gizmo_config.config_mut::<DefaultGizmoConfigGroup>();
    let want_xray =
        matches!(cs.debug, DebugMode::Bones | DebugMode::Dangly) || cs.creator.shows_cloth_guide();
    let target_bias = if want_xray { -1.0 } else { 0.0 };
    if (config.depth_bias - target_bias).abs() > 1e-4 {
        config.depth_bias = target_bias;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DebugBoneKind {
    Skip,
    Bone { draw_parent_line: bool },
    Hook { draw_parent_line: bool },
}

fn is_non_skeletal_marker(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("camerahook")
        || matches!(
            lower.as_str(),
            "cutscenedummy"
                | "freelookhook"
                | "lookathook"
                | "lightsaberhook"
                | "deflecthook"
                | "deflect"
                | "headconjure"
                | "handconjure"
                | "impact"
                | "impact_bolt"
        )
}

fn is_attachment_hook(name: &str) -> bool {
    if is_non_skeletal_marker(name) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower.contains("hook") || lower == "rhand" || lower == "lhand"
}

fn classify_debug_bones(ir: &ModelIr) -> Vec<DebugBoneKind> {
    let n = ir.nodes.len();
    if n == 0 {
        return Vec::new();
    }

    let mut skinned_mesh_nodes = vec![false; n];
    let mut rigid_mesh_nodes = vec![false; n];
    for mesh in &ir.meshes {
        if mesh.node < n {
            if mesh.skinned || mesh.skin.is_some() {
                skinned_mesh_nodes[mesh.node] = true;
            } else {
                rigid_mesh_nodes[mesh.node] = true;
            }
        }
    }

    let mut aux_nodes = vec![false; n];
    for light in &ir.lights {
        if light.node < n {
            aux_nodes[light.node] = true;
        }
    }
    for emitter in &ir.emitters {
        if emitter.node < n {
            aux_nodes[emitter.node] = true;
        }
    }

    // Primary seed set: real skeletal joints referenced by skin meshes.
    // Exclude skinned mesh carrier nodes to guard against unweighted-vertex fallback
    // pushing `mesh_node` itself into `skin.joints`.
    let mut seeds = vec![false; n];
    for mesh in &ir.meshes {
        if let Some(skin) = &mesh.skin {
            for &joint in &skin.joints {
                if joint < n
                    && !skinned_mesh_nodes[joint]
                    && !aux_nodes[joint]
                    && !is_non_skeletal_marker(&ir.nodes[joint].name)
                {
                    seeds[joint] = true;
                }
            }
        }
    }

    let mut seed_count = seeds.iter().filter(|&&s| s).count();
    if seed_count == 0 {
        // Fallback for rigid-only models (e.g. droids, held props/weapons).
        for (i, node) in ir.nodes.iter().enumerate() {
            if node.parent.is_some()
                && !aux_nodes[i]
                && !skinned_mesh_nodes[i]
                && !is_non_skeletal_marker(&node.name)
                && !is_attachment_hook(&node.name)
                && (rigid_mesh_nodes[i] || node.animated)
            {
                seeds[i] = true;
            }
        }
        seed_count = seeds.iter().filter(|&&s| s).count();
    }

    let mut is_bone = vec![false; n];
    if seed_count > 0 {
        let mut subtree_seeds = vec![0usize; n];
        for (seed_idx, &is_seed) in seeds.iter().enumerate() {
            if !is_seed {
                continue;
            }
            let mut cur = Some(seed_idx);
            let mut steps = 0usize;
            while let Some(idx) = cur {
                if idx >= n || steps > n {
                    break;
                }
                subtree_seeds[idx] += 1;
                cur = ir.nodes[idx].parent;
                steps += 1;
            }
        }

        let mut strictly_above_lca = vec![false; n];
        for (i, node) in ir.nodes.iter().enumerate() {
            if subtree_seeds[i] == seed_count
                && let Some(p) = node.parent
                && p < n
            {
                strictly_above_lca[p] = true;
            }
        }

        for (i, node) in ir.nodes.iter().enumerate() {
            let is_root_container = !seeds[i]
                && (node.parent.is_none() || node.name.eq_ignore_ascii_case("cutscenedummy"));
            if subtree_seeds[i] > 0
                && !strictly_above_lca[i]
                && !skinned_mesh_nodes[i]
                && !aux_nodes[i]
                && !is_root_container
            {
                is_bone[i] = true;
            }
        }
    }

    ir.nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            if is_bone[i] {
                let draw_parent_line = node.parent.is_some_and(|p| p < n && is_bone[p]);
                if is_attachment_hook(&node.name) {
                    DebugBoneKind::Hook { draw_parent_line }
                } else {
                    DebugBoneKind::Bone { draw_parent_line }
                }
            } else if !skinned_mesh_nodes[i]
                && !aux_nodes[i]
                && is_attachment_hook(&node.name)
                && node.parent.is_some_and(|p| p < n && is_bone[p])
            {
                DebugBoneKind::Hook {
                    draw_parent_line: true,
                }
            } else {
                DebugBoneKind::Skip
            }
        })
        .collect()
}

/// System: draws Phase 4 diagnostic overlays (live skinned wireframe, x-ray
/// bones/hooks, dangly constraint heatmap, live shadow capsules) with Bevy `Gizmos`.
pub(crate) fn draw_character_debug(
    cs: Res<CharacterState>,
    scene: Option<Res<SceneContent>>,
    scene_models: Query<(Entity, &SceneModel)>,
    globals: Query<&GlobalTransform>,
    mut gizmos: Gizmos,
) {
    if matches!(
        cs.debug,
        DebugMode::Off | DebugMode::Channel(_) | DebugMode::Shader(..)
    ) {
        return;
    }
    let Some(scene) = scene else { return };
    for (root_ent, sm) in &scene_models {
        if sm.index < cs.stage_model_count {
            continue;
        }
        let Some(placed) = scene.0.models.get(sm.index) else {
            continue;
        };
        match cs.debug {
            DebugMode::Bones => {
                let kinds = classify_debug_bones(&placed.ir);
                for (node_idx, node) in placed.ir.nodes.iter().enumerate() {
                    let (is_hook, draw_parent_line) = match kinds.get(node_idx).copied() {
                        Some(DebugBoneKind::Bone { draw_parent_line }) => (false, draw_parent_line),
                        Some(DebugBoneKind::Hook { draw_parent_line }) => (true, draw_parent_line),
                        Some(DebugBoneKind::Skip) | None => continue,
                    };
                    let Some(&ent) = sm.nodes.get(node_idx) else {
                        continue;
                    };
                    let Ok(gt) = globals.get(ent) else { continue };
                    let pos = gt.translation();
                    let color = if is_hook {
                        Color::srgb(0.1, 1.0, 0.3)
                    } else {
                        Color::srgb(1.0, 0.85, 0.2)
                    };
                    if draw_parent_line
                        && let Some(parent_idx) = node.parent
                        && let Some(&parent_ent) = sm.nodes.get(parent_idx)
                        && let Ok(pgt) = globals.get(parent_ent)
                    {
                        gizmos.line(pgt.translation(), pos, color);
                    }
                    // Small joint marker cross so every live bone pivot reads clearly.
                    let j = if is_hook { 0.015 } else { 0.010 };
                    gizmos.line(pos - Vec3::X * j, pos + Vec3::X * j, color);
                    gizmos.line(pos - Vec3::Y * j, pos + Vec3::Y * j, color);
                    gizmos.line(pos - Vec3::Z * j, pos + Vec3::Z * j, color);
                    if is_hook {
                        let axis = 0.06;
                        gizmos.line(pos, pos + gt.right() * axis, Color::srgb(1.0, 0.2, 0.2));
                        gizmos.line(pos, pos + gt.up() * axis, Color::srgb(0.2, 1.0, 0.2));
                        gizmos.line(pos, pos + gt.back() * axis, Color::srgb(0.2, 0.5, 1.0));
                    }
                }
            }
            DebugMode::Dangly => {
                for mesh in &placed.ir.meshes {
                    let Some(dangly) = &mesh.dangly else {
                        continue;
                    };
                    let Some(&ent) = sm.nodes.get(mesh.node) else {
                        continue;
                    };
                    let Ok(gt) = globals.get(ent) else { continue };
                    let skin_mats = live_skin_matrices(mesh, sm, &globals);
                    let max_c = dangly.constraints.iter().copied().fold(0.001_f32, f32::max);
                    for (v_idx, &c) in dangly.constraints.iter().enumerate().step_by(2) {
                        if v_idx >= mesh.positions.len() {
                            break;
                        }
                        let w = live_vertex_world(mesh, v_idx, gt, skin_mats.as_deref());
                        let t = (c / max_c).clamp(0.0, 1.0);
                        // Blue = pinned (0), Yellow/Red = free tip (1).
                        let color = Color::srgb(t, 1.0 - (t - 0.5).abs() * 2.0, 1.0 - t);
                        gizmos.line(w, w + Vec3::Y * 0.012, color);
                    }
                }
            }
            DebugMode::Wireframe => {
                for mesh in &placed.ir.meshes {
                    let Some(&ent) = sm.nodes.get(mesh.node) else {
                        continue;
                    };
                    let Ok(gt) = globals.get(ent) else { continue };
                    let skin_mats = live_skin_matrices(mesh, sm, &globals);
                    let step = (mesh.indices.len() / 3 / 4000).max(1);
                    for tri in mesh.indices.as_chunks::<3>().0.iter().step_by(step) {
                        let a = live_vertex_world(mesh, tri[0] as usize, gt, skin_mats.as_deref());
                        let b = live_vertex_world(mesh, tri[1] as usize, gt, skin_mats.as_deref());
                        let c = live_vertex_world(mesh, tri[2] as usize, gt, skin_mats.as_deref());
                        let col = Color::srgba(0.25, 0.9, 1.0, 0.7);
                        gizmos.line(a, b, col);
                        gizmos.line(b, c, col);
                        gizmos.line(c, a, col);
                    }
                }
            }
            DebugMode::Capsules => {
                if placed.hook.is_none()
                    && let Ok(root_gt) = globals.get(root_ent)
                {
                    let col = Color::srgb(0.2, 1.0, 0.4);
                    for (a, b, r) in build_character_capsules(placed, sm, root_gt, &globals) {
                        gizmos.line(a, b, col);
                        let axis = (b - a).normalize_or(Vec3::Y);
                        let rot = Quat::from_rotation_arc(Vec3::Z, axis);
                        gizmos.circle(Isometry3d::new(a, rot), r, col);
                        gizmos.circle(Isometry3d::new(b, rot), r, col);
                    }
                    let base = root_gt.translation();
                    gizmos.circle(
                        Isometry3d::new(
                            base + Vec3::Y * 0.02,
                            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                        ),
                        0.35,
                        col,
                    );
                }
            }
            DebugMode::Off | DebugMode::Channel(_) | DebugMode::Shader(..) => {}
        }
    }
}

/// Applies or restores a Phase 4 PBR channel view (`albedo`, `normal`,
/// `roughness`, `metalness`, `cavity`, `coat`) in-place via `SharedImages`!
pub(crate) fn apply_channel_view(
    cs: &mut CharacterState,
    channel: Option<&str>,
    scene: &mut LoadedScene,
    images: &mut Assets<Image>,
) -> Result<String, String> {
    // Always restore prior textures first.
    if !cs.channel_backup.is_empty() {
        let backup = std::mem::take(&mut cs.channel_backup);
        for (name, orig) in backup {
            scene.images.replace_variants(&name, &orig, images);
            scene.textures.insert(name, orig);
        }
    }
    let Some(ch) = channel else {
        cs.debug = DebugMode::Off;
        return Ok("ok: debug off".into());
    };
    let ch_lower = ch.to_ascii_lowercase();
    if !matches!(
        ch_lower.as_str(),
        "albedo" | "normal" | "roughness" | "metalness" | "cavity" | "coat"
    ) {
        return Err("channel takes albedo, normal, roughness, metalness, cavity, or coat".into());
    }
    // Collect diffuse texture keys of the active character.
    let mut diffuse_keys: BTreeSet<String> = BTreeSet::new();
    for placed in &scene.models[cs.stage_model_count..] {
        for mesh in &placed.ir.meshes {
            if let Some(tex) = &mesh.texture {
                diffuse_keys.insert(tex.clone());
            }
        }
    }
    for key in diffuse_keys {
        let Some(orig) = scene.textures.get(&key).cloned() else {
            continue;
        };
        let lower = key.to_ascii_lowercase();
        let vis = match ch_lower.as_str() {
            "albedo" => Some(orig.clone()),
            "normal" => scene.textures.get(&format!("{lower}.kjk_n")).cloned(),
            "roughness" | "metalness" | "cavity" | "coat" => scene
                .textures
                .get(&format!("{lower}.kjk_rm"))
                .and_then(|rm| extract_rm_channel(rm, &ch_lower)),
            _ => None,
        };
        if let Some(vis_tex) = vis {
            cs.channel_backup.insert(key.clone(), orig);
            scene.images.replace_variants(&key, &vis_tex, images);
            scene.textures.insert(key, vis_tex);
        }
    }
    cs.debug = DebugMode::Channel(ch_lower.clone());
    Ok(format!("ok: channel view {ch_lower}"))
}

fn extract_rm_channel(rm: &TextureIr, channel: &str) -> Option<TextureIr> {
    let top = rm.mips.first()?;
    let w = rm.width as usize;
    let h = rm.height as usize;
    let rgba = asset_odyssey::texture::level_rgba(rm.encoding, top, w, h)?;
    let mut out = vec![255u8; w * h * 4];
    for (src, dst) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let v = match channel {
            "roughness" => src[0],
            "metalness" => src[1],
            "cavity" => src[2],
            "coat" => 255u8.saturating_sub(src[3]),
            _ => src[0],
        };
        dst[0] = v;
        dst[1] = v;
        dst[2] = v;
        dst[3] = 255;
    }
    Some(TextureIr {
        width: rm.width,
        height: rm.height,
        encoding: Encoding::Rgba8,
        mips: vec![out],
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// Interactive turntable orbit camera system for Character Preview Mode
/// (left-drag orbits, scroll zooms, middle-drag pans Z height).
pub(crate) fn orbit_camera(
    mut cs: ResMut<CharacterState>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: MessageReader<bevy::input::mouse::MouseMotion>,
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut camera_request: ResMut<console::CameraRequest>,
    ui_state: Option<Res<crate::ui::UiState>>,
) {
    // Only orbit/pan when a drag started inside the 3D viewport (never while
    // dragging sidebar sliders or flying with right-click), and only scroll-zoom
    // while the pointer hovers the 3D viewport (never while scrolling sidebars).
    if buttons.pressed(MouseButton::Right) || ui_state.as_ref().is_some_and(|u| u.dragging) {
        cs.orbit_dragging = false;
        motion.clear();
        wheel.clear();
        return;
    }
    let left_or_mid_just =
        buttons.just_pressed(MouseButton::Left) || buttons.just_pressed(MouseButton::Middle);
    let left_or_mid_held =
        buttons.pressed(MouseButton::Left) || buttons.pressed(MouseButton::Middle);
    if left_or_mid_just && cs.pointer_in_viewport {
        cs.orbit_dragging = true;
    } else if !left_or_mid_held {
        cs.orbit_dragging = false;
    }

    let mut delta = Vec2::ZERO;
    for ev in motion.read() {
        delta += ev.delta;
    }
    let mut scroll = 0.0_f32;
    for ev in wheel.read() {
        scroll += ev.y;
    }
    let mut changed = false;
    if cs.orbit_dragging && buttons.pressed(MouseButton::Left) && delta.length_squared() > 0.0 {
        cs.orbit_yaw_deg = (cs.orbit_yaw_deg - delta.x * 0.45).rem_euclid(360.0);
        cs.orbit_pitch_deg = (cs.orbit_pitch_deg - delta.y * 0.35).clamp(-80.0, 80.0);
        changed = true;
    }
    if cs.orbit_dragging && buttons.pressed(MouseButton::Middle) && delta.length_squared() > 0.0 {
        cs.orbit_target[2] = (cs.orbit_target[2] + delta.y * 0.004 * cs.orbit_distance)
            .clamp(cs.at[2] - 0.2, cs.at[2] + 2.4);
        changed = true;
    }
    if cs.pointer_in_viewport && scroll.abs() > 0.0 {
        cs.orbit_distance = (cs.orbit_distance * (1.0 - scroll * 0.10)).clamp(0.18, 12.0);
        changed = true;
    }
    if changed {
        camera_request.0 = Some(orbit_to_camera_pose_fov(
            cs.orbit_target,
            cs.orbit_distance,
            cs.orbit_yaw_deg,
            cs.orbit_pitch_deg,
            cs.fov_deg,
        ));
    }
}

/// Handles all Character Preview Mode agent-link / console commands (`character`,
/// `stage`, `light_yaw`, `clip`, `talk`, `speech`, `eyelids`, `physics`,
/// `debug`, `camera preset`, `lighting`, `reload`). Returns `Some(answer)` if
/// handled, `None` to fall through to standard level-editor commands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_command(
    words: &[&str],
    state: &mut EditorState,
    cs: &mut CharacterState,
    camera_request: &mut console::CameraRequest,
    lighting_mode: Option<&mut kjk_game::rolloff::LightingMode>,
    commands: &mut Commands,
    content: Option<&mut ResMut<SceneContent>>,
    scene_models: &Query<(Entity, &SceneModel)>,
    transforms: &mut Query<&mut Transform>,
    images: &mut Assets<Image>,
) -> Option<String> {
    match words {
        ["reload"] => {
            state.manual_reload_requested = true;
            Some("ok: reloading assets".into())
        }
        ["lighting", mode] => {
            let mode_lower = mode.to_ascii_lowercase();
            match mode_lower.as_str() {
                "enhanced" => {
                    state.light_view = kjk_game::light_mode::Mode::Off;
                    if let Some(lm) = lighting_mode {
                        *lm = kjk_game::rolloff::LightingMode::Enhanced;
                    }
                    Some("ok: lighting enhanced".into())
                }
                "classic" => {
                    state.light_view = kjk_game::light_mode::Mode::Off;
                    if let Some(lm) = lighting_mode {
                        *lm = kjk_game::rolloff::LightingMode::Classic;
                    }
                    Some("ok: lighting classic".into())
                }
                "baked" => {
                    state.light_view = kjk_game::light_mode::Mode::Baked;
                    if let Some(lm) = lighting_mode {
                        *lm = kjk_game::rolloff::LightingMode::Baked;
                    }
                    Some("ok: lighting baked".into())
                }
                _ => Some("lighting takes enhanced, classic, or baked".into()),
            }
        }
        ["camera", "preset", name] => {
            if let Some((pose, target, dist, yaw, pitch)) =
                camera_preset_pose_fov(name, cs.at, cs.yaw_deg, cs.fov_deg)
            {
                cs.orbit_target = target;
                cs.orbit_distance = dist;
                cs.orbit_yaw_deg = yaw;
                cs.orbit_pitch_deg = pitch;
                camera_request.0 = Some(pose);
                Some(format!("ok: camera preset {name}"))
            } else {
                Some(
                    "camera preset takes front, back, flank, left, right, face, eyes, macro, mouth, nape, hips, or full"
                        .into(),
                )
            }
        }
        ["camera", "fov", val] => match val.parse::<f32>() {
            Ok(deg) if deg.is_finite() => {
                cs.fov_deg = deg.clamp(12.0, 90.0);
                camera_request.0 = Some(orbit_to_camera_pose_fov(
                    cs.orbit_target,
                    cs.orbit_distance,
                    cs.orbit_yaw_deg,
                    cs.orbit_pitch_deg,
                    cs.fov_deg,
                ));
                Some(format!("ok: camera fov {:.1}", cs.fov_deg))
            }
            _ => Some("camera fov takes degrees (12..=90)".into()),
        },
        ["light_yaw", deg] => match deg.parse::<f32>() {
            Ok(d) if d.is_finite() => {
                cs.light_yaw_deg = d.rem_euclid(360.0);
                cs.ask_reload(PendingAction::FullStage);
                Some(format!("ok: light_yaw {:.1}", cs.light_yaw_deg))
            }
            _ => Some("light_yaw takes degrees".into()),
        },
        ["light_set", "load", file @ ..] if !file.is_empty() => {
            // A path may have spaces in it.
            match light_sets::load(std::path::Path::new(&file.join(" "))) {
                Ok(names) => {
                    cs.ask_reload(PendingAction::FullStage);
                    Some(format!("ok: light sets {}", names.join(", ")))
                }
                Err(why) => Some(why),
            }
        }
        ["light_set", name] => match light_sets::find(name) {
            Some(set) => {
                cs.light_set = set.name.into();
                cs.ask_reload(PendingAction::FullStage);
                Some(format!("ok: light_set {}", set.name))
            }
            None => Some(format!(
                "light_set takes one of: {}",
                light_sets::all()
                    .iter()
                    .map(|s| s.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        },
        ["stage", name, rest @ ..] => {
            cs.stage = (*name).to_ascii_lowercase();
            if rest.len() >= 3
                && let (Ok(x), Ok(y), Ok(z)) = (
                    rest[0].parse::<f32>(),
                    rest[1].parse::<f32>(),
                    rest[2].parse::<f32>(),
                )
            {
                cs.at = [x, y, z];
                if let Some(Ok(yaw)) = rest.get(3).map(|w| w.parse::<f32>()) {
                    cs.yaw_deg = yaw;
                }
            }
            cs.ask_reload(PendingAction::FullStage);
            Some(format!("ok: stage {}", cs.stage))
        }
        ["character", words @ ..] if crate::creator::is_command(words) => {
            Some(crate::creator::command(words, state, cs))
        }
        ["character", "mannequin", preset] => Some(MannequinPreset::parse(preset).map_or_else(
            || "mannequin takes female or male".into(),
            |preset| format!("ok: {}", show_mannequin(cs, preset)),
        )),
        ["character", "appearance", row] => match row.parse::<u32>() {
            Ok(n) => {
                cs.spec.appearance = Some(n);
                cs.spec.body = None;
                cs.spec.body_tex = None;
                cs.mpfb.sync_active_from_appearance(n);
                cs.ask_reload(PendingAction::CharacterOnly);
                Some(format!("ok: appearance {n}"))
            }
            Err(_) => Some("appearance takes a numeric appearance.2da row".into()),
        },
        ["character", "body", val] => {
            cs.spec.body = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: body {val}"))
        }
        ["character", "body_tex", val] => {
            cs.spec.body_tex = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: body_tex {val}"))
        }
        ["character", "head", val] => {
            cs.spec.head = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: head {val}"))
        }
        ["character", "head_tex", val] => {
            cs.spec.head_tex = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: head_tex {val}"))
        }
        ["character", "armor", val] => {
            cs.spec.armor = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: armor {val}"))
        }
        ["character", "headgear", val] => {
            cs.spec.headgear = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: headgear {val}"))
        }
        ["character", "rhand", val] => {
            cs.spec.rhand = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: rhand {val}"))
        }
        ["character", "lhand", val] => {
            cs.spec.lhand = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: lhand {val}"))
        }
        ["character", "hook", node, mdl] => {
            cs.spec
                .custom_hooks
                .retain(|(n, _)| !n.eq_ignore_ascii_case(node));
            if !mdl.eq_ignore_ascii_case("none") {
                cs.spec
                    .custom_hooks
                    .push(((*node).to_string(), (*mdl).to_string()));
            }
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!("ok: hook {node} = {mdl}"))
        }
        ["character", "compare", toggle] => {
            cs.compare_vanilla =
                matches!(toggle.to_ascii_lowercase().as_str(), "on" | "1" | "true");
            cs.ask_reload(PendingAction::CharacterOnly);
            Some(format!(
                "ok: vanilla compare {}",
                if cs.compare_vanilla { "on" } else { "off" }
            ))
        }
        ["lod", level] | ["character", "lod", level] => {
            let norm = level.to_ascii_lowercase();
            let (label, tier) = match norm.as_str() {
                "high" | "lod0" => ("high", kjk_game::scene::DetailTier::High),
                "med" | "medium" | "lod1" => ("medium", kjk_game::scene::DetailTier::Medium),
                "low" | "lod2" => ("low", kjk_game::scene::DetailTier::Low),
                "auto" => ("auto", kjk_game::scene::DetailTier::High),
                _ => return Some("lod takes one of: high, med, low, auto".into()),
            };
            kjk_game::scene::set_character_detail(tier);
            kjk_game::scene::set_texture_detail(tier);
            cs.lod_override = label.to_string();
            cs.ask_reload(PendingAction::CharacterLod);
            Some(format!("ok: lod {label}"))
        }
        ["shot", "triptych", rest @ ..] => {
            let name = rest
                .first()
                .copied()
                .filter(|s| !s.contains('x'))
                .unwrap_or("triptych.png");
            let (w, h) = rest
                .iter()
                .find_map(|s| crate::parse_size(s).ok())
                .unwrap_or((1920, 1080));
            let out = if Path::new(name).is_absolute() {
                PathBuf::from(name)
            } else {
                state.setup.project.folder.join(name)
            };
            let panel_w = (w / 3).max(1);
            let stem = out
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "triptych".into());
            let dir = out.parent().unwrap_or_else(|| Path::new("."));
            let panel_paths = [
                dir.join(format!(".{stem}_panel0.png")),
                dir.join(format!(".{stem}_panel1.png")),
                dir.join(format!(".{stem}_panel2.png")),
            ];
            cs.triptych = Some(TriptychCapture {
                out_path: out.clone(),
                final_size: (w, h),
                panel_size: (panel_w, h),
                panel_paths,
                saved_target: cs.orbit_target,
                saved_distance: cs.orbit_distance,
                saved_yaw_deg: cs.orbit_yaw_deg,
                saved_pitch_deg: cs.orbit_pitch_deg,
                step: 0,
                pending_ticket: None,
            });
            Some(format!(
                "ok: triptych queued -> {} ({w}x{h})",
                out.display()
            ))
        }
        ["__triptych", out_path, w_str, h_str] => {
            let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) else {
                return Some("triptych: invalid size".into());
            };
            let out = PathBuf::from(out_path);
            let panel_w = (w / 3).max(1);
            let stem = out
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "triptych".into());
            let dir = out.parent().unwrap_or_else(|| Path::new("."));
            let panel_paths = [
                dir.join(format!(".{stem}_panel0.png")),
                dir.join(format!(".{stem}_panel1.png")),
                dir.join(format!(".{stem}_panel2.png")),
            ];
            cs.triptych = Some(TriptychCapture {
                out_path: out,
                final_size: (w, h),
                panel_size: (panel_w, h),
                panel_paths,
                saved_target: cs.orbit_target,
                saved_distance: cs.orbit_distance,
                saved_yaw_deg: cs.orbit_yaw_deg,
                saved_pitch_deg: cs.orbit_pitch_deg,
                step: 0,
                pending_ticket: None,
            });
            Some(format!("ok: triptych started ({w}x{h})"))
        }
        ["repro"] | ["repro", "copy"] => {
            let line = crate::repro::format_repro(cs);
            state.copied = Some(line.clone());
            cs.repro_copied_at = Some(Instant::now());
            Some(line)
        }
        ["repro", "apply", rest @ ..] => {
            let raw = rest.join(" ");
            match crate::repro::parse_repro(&raw) {
                Ok(snap) => Some(apply_repro_snapshot(
                    snap,
                    state,
                    cs,
                    camera_request,
                    commands,
                    content,
                    scene_models,
                    transforms,
                )),
                Err(why) => Some(format!("repro apply failed: {why}")),
            }
        }
        ["clip", "play"] => {
            cs.clip_playing = true;
            Some("ok: clip playing".into())
        }
        ["clip", "pause"] => {
            cs.clip_playing = false;
            Some(format!("ok: clip paused at {:.3} s", cs.clip_time))
        }
        ["clip", "speed", val] => match val.parse::<f32>() {
            Ok(s) if s.is_finite() && (0.0..=10.0).contains(&s) => {
                cs.clip_speed = s;
                Some(format!("ok: clip speed {s:.2}x"))
            }
            _ => Some("clip speed takes a number in 0..=10".into()),
        },
        ["clip", "time", val] => match val.parse::<f32>() {
            Ok(t) if t.is_finite() && t >= 0.0 => {
                cs.clip_time = t;
                cs.clip_playing = false;
                Some(format!("ok: clip scrubbed to {t:.3} s"))
            }
            _ => Some("clip time takes a non-negative number (seconds)".into()),
        },
        ["clip", "reel"] => match cs.start_reel(cs.reel.preset) {
            Ok(msg) => Some(msg),
            Err(why) => Some(why),
        },
        ["clip", "reel", arg] => match arg.to_ascii_lowercase().as_str() {
            "stop" | "off" => {
                cs.reel.active = false;
                cs.pending_reel_clip = None;
                cs.resumes_clip = false;
                Some("ok: showcase reel stopped".into())
            }
            "next" => match cs.step_reel(1) {
                Ok(msg) => Some(msg),
                Err(why) => Some(why),
            },
            "prev" | "back" => match cs.step_reel(-1) {
                Ok(msg) => Some(msg),
                Err(why) => Some(why),
            },
            other => match ReelPreset::parse(other) {
                Some(preset) => match cs.start_reel(preset) {
                    Ok(msg) => Some(msg),
                    Err(why) => Some(why),
                },
                None => Some("usage: clip reel [action|move|saber|emote|next|prev|stop]".into()),
            },
        },
        ["clip", name, rest @ ..] => {
            cs.reel.active = false;
            cs.pending_reel_clip = None;
            cs.resumes_clip = false;
            if let Some(t) = rest.first().and_then(|s| s.parse::<f32>().ok()) {
                cs.clip_time = t.max(0.0);
                cs.clip_playing = false;
            } else {
                cs.clip_time = 0.0;
                cs.clip_playing = true;
            }
            let Some(content) = content else {
                return Some("no scene loaded".into());
            };
            let scene = &mut *content.bypass_change_detection().0;
            match apply_clip_live(
                commands,
                &state.setup.resolver,
                cs,
                name,
                scene,
                scene_models,
                transforms,
            ) {
                Ok(msg) => Some(msg),
                Err(why) => Some(why),
            }
        }
        ["talk", "off"] => {
            cs.speech = None;
            Some("ok: speech off".into())
        }
        ["talk", vo, rest @ ..] => {
            let at = rest.first().and_then(|s| s.parse::<f32>().ok());
            let Some(content) = content else {
                return Some("no scene loaded".into());
            };
            match start_speech_preview(&state.setup.resolver, cs, vo, at, &content.0, scene_models)
            {
                Ok(msg) => Some(msg),
                Err(why) => Some(why),
            }
        }
        ["speech", "coarticulation", toggle] => {
            let on = matches!(toggle.to_ascii_lowercase().as_str(), "on" | "1" | "true");
            if let Some(ref mut speech) = cs.speech {
                speech.coarticulation = on;
            }
            Some(format!(
                "ok: speech coarticulation {}",
                if on { "on" } else { "off" }
            ))
        }
        ["face", rest @ ..] => {
            let scene = content.map(|content| &**content);
            Some(crate::face_cmd::command(rest, cs, scene))
        }
        ["eyelids", gain, max_deg] => match (gain.parse::<f32>(), max_deg.parse::<f32>()) {
            (Ok(g), Ok(m)) if g.is_finite() && m.is_finite() => {
                cs.eyelid_override = Some((g, m));
                if let Some(active) = cs.active_clip.clone()
                    && let Some(content) = content
                {
                    let scene = &mut *content.bypass_change_detection().0;
                    let _ = apply_clip_live(
                        commands,
                        &state.setup.resolver,
                        cs,
                        &active,
                        scene,
                        scene_models,
                        transforms,
                    );
                }
                Some(format!("ok: eyelids gain={g:.2} max_turn={m:.1}°"))
            }
            _ => Some("eyelids takes GAIN MAX_TURN_DEG".into()),
        },
        ["physics", "on"] => {
            cs.physics_enabled = true;
            Some("ok: physics on".into())
        }
        ["physics", "off"] => {
            cs.physics_enabled = false;
            Some("ok: physics off".into())
        }
        ["physics", "reset"] => {
            cs.impulse = None;
            cs.wind_x = 0.0;
            cs.ask_reload(PendingAction::CharacterOnly);
            Some("ok: physics reset".into())
        }
        ["physics", "wind", val] => match val.parse::<f32>() {
            Ok(w) if w.is_finite() => {
                cs.wind_x = w;
                Some(format!("ok: physics wind {w:.2}"))
            }
            _ => Some("physics wind takes a number".into()),
        },
        ["physics", "impulse", kind] => {
            let parsed = match kind.to_ascii_lowercase().as_str() {
                "spin" => Some((ImpulseKind::Spin, 1.2)),
                "hop" => Some((ImpulseKind::Hop, 0.7)),
                "shake" => Some((ImpulseKind::Shake, 0.9)),
                _ => None,
            };
            match parsed {
                Some((k, duration)) => {
                    cs.impulse = Some(PhysicsImpulse {
                        kind: k,
                        elapsed: 0.0,
                        duration,
                    });
                    Some(format!("ok: physics impulse {kind}"))
                }
                None => Some("physics impulse takes spin, hop, or shake".into()),
            }
        }
        ["debug", "off"] => {
            if let Some(content) = content {
                let scene = &mut *content.bypass_change_detection().0;
                let _ = apply_channel_view(cs, None, scene, images);
            } else {
                cs.debug = DebugMode::Off;
            }
            Some("ok: debug off".into())
        }
        ["debug", "wireframe"] => {
            if !cs.channel_backup.is_empty()
                && let Some(content) = content
            {
                let scene = &mut *content.bypass_change_detection().0;
                let _ = apply_channel_view(cs, None, scene, images);
            }
            cs.debug = DebugMode::Wireframe;
            Some("ok: debug wireframe".into())
        }
        ["debug", "bones"] => {
            if !cs.channel_backup.is_empty()
                && let Some(content) = content
            {
                let scene = &mut *content.bypass_change_detection().0;
                let _ = apply_channel_view(cs, None, scene, images);
            }
            cs.debug = DebugMode::Bones;
            Some("ok: debug bones".into())
        }
        ["debug", "dangly"] => {
            if !cs.channel_backup.is_empty()
                && let Some(content) = content
            {
                let scene = &mut *content.bypass_change_detection().0;
                let _ = apply_channel_view(cs, None, scene, images);
            }
            cs.debug = DebugMode::Dangly;
            Some("ok: debug dangly".into())
        }
        ["debug", "capsules"] => {
            if !cs.channel_backup.is_empty()
                && let Some(content) = content
            {
                let scene = &mut *content.bypass_change_detection().0;
                let _ = apply_channel_view(cs, None, scene, images);
            }
            cs.debug = DebugMode::Capsules;
            Some("ok: debug capsules".into())
        }
        ["debug", "self_shadow", toggle] => {
            let on = matches!(toggle.to_ascii_lowercase().as_str(), "on" | "1" | "true");
            cs.self_shadow = on;
            Some(format!(
                "ok: debug self_shadow {}",
                if on { "on" } else { "off" }
            ))
        }
        ["debug", "studio_ibl", toggle] => {
            let on = matches!(toggle.to_ascii_lowercase().as_str(), "on" | "1" | "true");
            cs.studio_ibl = on;
            Some(format!(
                "ok: debug studio_ibl {}",
                if on { "on" } else { "off" }
            ))
        }
        ["debug", mode]
            if matches!(
                mode.to_ascii_lowercase().as_str(),
                "diffuse"
                    | "specular"
                    | "skin_mask"
                    | "roughness"
                    | "cavity"
                    | "tangent_rejected"
                    | "final_normal"
                    | "clay"
                    | "shadows"
            ) =>
        {
            if !cs.channel_backup.is_empty()
                && let Some(content) = content
            {
                let scene = &mut *content.bypass_change_detection().0;
                let _ = apply_channel_view(cs, None, scene, images);
            }
            let (id, label) = match mode.to_ascii_lowercase().as_str() {
                "diffuse" => (1, "diffuse"),
                "specular" => (2, "specular"),
                "skin_mask" => (3, "skin_mask"),
                "roughness" => (4, "roughness"),
                "cavity" => (5, "cavity"),
                "tangent_rejected" => (6, "tangent_rejected"),
                "final_normal" => (7, "final_normal"),
                "clay" => (8, "clay"),
                _ => (9, "shadows"),
            };
            cs.debug = DebugMode::Shader(id, label);
            Some(format!("ok: debug {label}"))
        }
        ["debug", "channel", ch] => {
            let Some(content) = content else {
                return Some("no scene loaded".into());
            };
            let scene = &mut *content.bypass_change_detection().0;
            match apply_channel_view(cs, Some(ch), scene, images) {
                Ok(msg) => Some(msg),
                Err(why) => Some(why),
            }
        }
        ["char", ..] => match run_builder_command(words, state, cs, None) {
            Ok(msg) => Some(msg),
            Err(why) => Some(why),
        },
        ["mpfb", ..] => Some(crate::mpfb::handle_mpfb_command(words, cs)),
        _ => None,
    }
}

/// Executes parametric character builder commands (`char controls`, `char preset`,
/// `char set`, `char equip`, `char mhr`, `char export`) synchronously so both the
/// `KJK_EDITOR_LINK` inbox and Studio UI get immediate validated answers.
pub(crate) fn run_builder_command(
    words: &[&str],
    state: &mut EditorState,
    cs: &mut CharacterState,
    link_folder: Option<&Path>,
) -> Result<String, String> {
    use character_gen::mhr::MhrPack;
    use character_gen::recipe::{CharacterRecipe, EquipKind, EquipManifest, HairMode};
    use character_gen::{GenerateOptions, bind_equipment_mod, generate_head_mod};

    match words {
        ["char", "controls"] => {
            let specs = CharacterRecipe::control_specs();
            let payload = serde_json::json!({
                "presets": CharacterRecipe::PRESET_NAMES,
                "equipment": ["robe", "armor", "none"],
                "controls": specs,
                "active_recipe": {
                    "name": cs.builder_recipe.name,
                    "recipe_hash": cs.builder_recipe.recipe_hash(),
                    "skin_swatch": cs.builder_recipe.skin_swatch.name(),
                    "skin_texture": cs.builder_recipe.skin_swatch.shared_texture_stem(),
                    "hair_style": cs.builder_recipe.hair_style.name(),
                    "hair_mode": cs.builder_recipe.hair_mode.name(),
                    "eye_color": cs.builder_recipe.eye_color.name(),
                    "equipment": cs.builder_equip.map(|e| e.name()),
                }
            });
            if let Some(dir) = link_folder {
                let text = serde_json::to_string_pretty(&payload)
                    .map_err(|e| format!("serializing char_controls.json: {e}"))?;
                let path = dir.join("char_controls.json");
                let tmp = dir.join("char_controls.json.new");
                std::fs::write(&tmp, text)
                    .and_then(|()| std::fs::rename(&tmp, &path))
                    .map_err(|e| format!("writing {}: {e}", path.display()))?;
                Ok(format!(
                    "ok: char_controls.json written ({} controls, {} presets)",
                    specs.len(),
                    CharacterRecipe::PRESET_NAMES.len()
                ))
            } else {
                Ok(format!(
                    "ok: {} controls, presets=[{}]",
                    specs.len(),
                    CharacterRecipe::PRESET_NAMES.join(", ")
                ))
            }
        }
        ["char", "preset", name] => {
            let recipe = CharacterRecipe::preset(name)?;
            let hash = recipe.recipe_hash();
            let swatch = recipe.skin_swatch.name();
            cs.builder_recipe = recipe;
            Ok(format!("ok: preset {name} (hash={hash}, skin={swatch})"))
        }
        ["char", "set", param, value] => {
            cs.builder_recipe.set_control(param, value)?;
            Ok(format!(
                "ok: set {param} = {value} (hash={})",
                cs.builder_recipe.recipe_hash()
            ))
        }
        ["char", "mhr", path] => {
            cs.builder_mhrpack = Some(PathBuf::from(path));
            Ok(format!("ok: mhrpack = {path}"))
        }
        ["char", "equip", kind, rest @ ..] => {
            let equip = match kind.to_ascii_lowercase().as_str() {
                "none" | "off" => None,
                other => Some(EquipKind::parse(other)?),
            };
            if let Some(hm_str) = rest.first() {
                cs.builder_recipe.hair_mode = HairMode::parse(hm_str)?;
            }
            cs.builder_equip = equip;
            Ok(format!(
                "ok: equip {} (hair_mode={})",
                cs.builder_equip.map_or("none", EquipKind::name),
                cs.builder_recipe.hair_mode.name()
            ))
        }
        ["char", "export", out_dir_str, rest @ ..] => {
            let out_dir = PathBuf::from(out_dir_str);
            // Safety guard (M11): refuse to overwrite an existing mod folder that was not
            // created by `kjk character_gen` (no `.kjk_char_gen.json` marker and non-empty `override/`).
            let marker_path = out_dir.join(".kjk_char_gen.json");
            if out_dir.join("override").exists() && !marker_path.exists() {
                return Err(format!(
                    "refusing to overwrite existing hand-authored mod folder {} (missing .kjk_char_gen.json marker)",
                    out_dir.display()
                ));
            }
            let mhr_arg = rest
                .first()
                .map(PathBuf::from)
                .or_else(|| cs.builder_mhrpack.clone())
                .or_else(|| std::env::var_os("KJK_MHRPACK").map(PathBuf::from));
            let pack = match mhr_arg.as_deref() {
                Some(p) if p.as_os_str() == "synthetic" => MhrPack::synthetic_test_fixture(),
                Some(p) => MhrPack::load(p)?,
                None => {
                    return Err(
                        "char export requires a .mhrpack path (pass as 4th arg, via 'char mhr <path>', or KJK_MHRPACK; pass 'synthetic' for offline testing)"
                            .into(),
                    );
                }
            };

            let ref_head_name = cs
                .spec
                .head
                .clone()
                .or_else(|| cs.stats.head_model.clone())
                .unwrap_or_else(|| "p_bastilah".to_string());
            let ref_body_name = cs
                .spec
                .body
                .clone()
                .or_else(|| {
                    (!cs.stats.body_model.is_empty()).then(|| cs.stats.body_model.clone())
                })
                .unwrap_or_else(|| "p_bastilaba".to_string());

            let ref_tmp = out_dir.join(".work_studio_ref");
            std::fs::create_dir_all(&ref_tmp)
                .map_err(|e| format!("creating {}: {e}", ref_tmp.display()))?;

            let dump_ref = |resref: &str| -> Result<PathBuf, String> {
                let mdl = state
                    .setup
                    .resolver
                    .read(resref, ResType::MDL)
                    .ok_or_else(|| format!("reference model {resref:?}.mdl not found in active VFS"))?;
                let mdx = state
                    .setup
                    .resolver
                    .read(resref, ResType::MDX)
                    .unwrap_or_else(Vec::new);
                let mdl_path = ref_tmp.join(format!("{}.mdl", resref.to_ascii_lowercase()));
                let mdx_path = ref_tmp.join(format!("{}.mdx", resref.to_ascii_lowercase()));
                std::fs::write(&mdl_path, mdl)
                    .map_err(|e| format!("writing {}: {e}", mdl_path.display()))?;
                std::fs::write(&mdx_path, mdx)
                    .map_err(|e| format!("writing {}: {e}", mdx_path.display()))?;
                Ok(mdl_path)
            };

            let ref_head_path = dump_ref(&ref_head_name)?;
            let opts = GenerateOptions {
                generate_lods: true,
                mhr_license_path: mhr_arg
                    .as_deref()
                    .and_then(Path::parent)
                    .map(|p| p.join("LICENSE.txt"))
                    .filter(|p| p.exists()),
            };

            let head_summary =
                generate_head_mod(&pack, &cs.builder_recipe, &ref_head_path, &out_dir, &opts)?;

            let equip_summary = if let Some(kind) = cs.builder_equip {
                let ref_body_path = dump_ref(&ref_body_name)?;
                let hash6 = &cs.builder_recipe.recipe_hash()[..6];
                let manifest = match kind {
                    // Use `pfbj*` prefix for Jedi Robes so `loose_wear` simulates the skirt natively!
                    EquipKind::Robe => EquipManifest::starter_jedi_robe(&format!("pfbj_{hash6}")),
                    EquipKind::Armor => {
                        EquipManifest::starter_republic_armor(&format!("pfbm_{hash6}"))
                    }
                };
                Some(bind_equipment_mod(
                    &pack,
                    &cs.builder_recipe,
                    &manifest,
                    &ref_body_path,
                    &out_dir,
                    &opts,
                )?)
            } else {
                None
            };

            let _ = std::fs::remove_dir_all(&ref_tmp);
            let _ = std::fs::write(
                out_dir.join("recipe.char.toml"),
                cs.builder_recipe.to_toml(),
            );
            let _ = std::fs::write(
                &marker_path,
                serde_json::json!({
                    "generator": "kjk character_gen",
                    "head": head_summary.model_name,
                    "recipe_hash": head_summary.recipe_hash,
                })
                .to_string(),
            );

            // Remount the exported mod directory into Studio's live VFS so the preview updates immediately.
            let canon_out = std::fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone());
            if !cs.mounted_mods.iter().any(|p| p == &canon_out) {
                cs.mounted_mods.push(canon_out);
            }
            let (new_install, _) = open_character_install(cs.game, &cs.mounted_mods, None)?;
            let new_resolver = new_install.resolver(None)?;
            kjk_game::viewer::forget_all();
            state.setup.install = Some(new_install);
            state.setup.resolver = new_resolver;

            cs.spec.head = Some(head_summary.model_name.clone());
            cs.spec.head_tex = None;
            if let Some(ref eq) = equip_summary {
                cs.spec.body = Some(eq.model_name.clone());
                cs.spec.body_tex = None;
                cs.spec.armor = None;
            }
            cs.ask_reload(PendingAction::CharacterOnly);

            let export_json = serde_json::json!({
                "out_dir": out_dir,
                "head": head_summary,
                "equipment": equip_summary,
            });
            cs.builder_last_export = Some(export_json.clone());
            if let Some(dir) = link_folder
                && let Ok(text) = serde_json::to_string_pretty(&export_json)
            {
                let path = dir.join("char_export.json");
                let tmp = dir.join("char_export.json.new");
                let _ = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path));
            }

            let eq_note = equip_summary
                .as_ref()
                .map(|eq| {
                    format!(
                        " + equip={} (clearance={:.1}mm, drift={:.4}mm)",
                        eq.model_name, eq.min_clearance_mm, eq.max_bone_drift_mm
                    )
                })
                .unwrap_or_else(String::new);
            Ok(format!(
                "ok: exported head={} (drift={:.4}mm, lods={}){} -> {}",
                head_summary.model_name,
                head_summary.max_bone_drift_mm,
                head_summary.lod_count,
                eq_note,
                out_dir.display()
            ))
        }
        _ => Err(
            "char takes: controls | preset <name> | set <param> <value> | equip <robe|armor|none> [hair_mode] | mhr <path> | export <out_dir> [mhrpack]"
                .into(),
        ),
    }
}

/// System: drains queued Character Preview Mode commands (`state.pending_char_commands`)
/// right before `tick_hot_reload` and `picture::hand_over`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_pending_commands(
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    mut cs: ResMut<CharacterState>,
    mut camera_request: ResMut<console::CameraRequest>,
    mut lighting_mode: Option<ResMut<kjk_game::rolloff::LightingMode>>,
    mut content: Option<ResMut<SceneContent>>,
    scene_models: Query<(Entity, &SceneModel)>,
    mut transforms: Query<&mut Transform>,
    mut images: ResMut<Assets<Image>>,
) {
    // Finish any deferred `repro apply` once an appearance/character reload finishes.
    if cs.pending_reload.is_none()
        && let Some(snap) = cs.pending_repro.take()
    {
        let reply = apply_repro_now(
            &snap,
            &mut state,
            &mut cs,
            &mut camera_request,
            &mut commands,
            content.as_mut(),
            &scene_models,
            &mut transforms,
        );
        state.say(reply);
    }

    // Apply any Showcase Reel step (or post-reload JA clip resume) cleanly
    // before draining interactive commands.
    if let Some(reel_clip) = cs.pending_reel_clip.take()
        && let Some(ref mut content_res) = content
    {
        if !std::mem::take(&mut cs.resumes_clip) {
            cs.clip_time = 0.0;
        }
        let scene = &mut *content_res.bypass_change_detection().0;
        match apply_clip_live(
            &mut commands,
            &state.setup.resolver,
            &mut cs,
            &reel_clip,
            scene,
            &scene_models,
            &mut transforms,
        ) {
            Ok(_) => {
                // Tighten reel dwell if an on-demand JA clip revealed its exact baked length.
                let exact_len = cs.active_clip_len;
                let is_loop = cs.active_clip_meta().is_some_and(|m| m.is_loop);
                let idx = cs.reel.index;
                if cs.reel.active
                    && exact_len > 0.1
                    && let Some(step) = cs.reel.steps.get_mut(idx)
                    && step.clip_id.eq_ignore_ascii_case(&reel_clip)
                {
                    if is_loop {
                        let reps = (2.1 / exact_len).round().clamp(2.0, 4.0);
                        step.dwell_anim_s = (reps * exact_len).max(1.4);
                    } else {
                        step.dwell_anim_s = exact_len.max(0.85);
                    }
                }
            }
            Err(why) => {
                state.say(format!("reel skip [{reel_clip}]: {why}"));
                let idx = cs.reel.index;
                if cs.reel.active && cs.reel.steps.len() > 1 {
                    cs.reel.steps.remove(idx);
                    cs.reel.index = idx % cs.reel.steps.len();
                    cs.reel.step_elapsed_s = 0.0;
                    if let Some(next) = cs.reel.current_step() {
                        cs.pending_reel_clip = Some(next.clip_id.clone());
                    }
                } else {
                    cs.reel.active = false;
                }
            }
        }
    }

    if state.pending_char_commands.is_empty() {
        return;
    }
    let mut queued = std::mem::take(&mut state.pending_char_commands).into_iter();
    while let Some(owned) = queued.next() {
        let words: Vec<&str> = owned.iter().map(String::as_str).collect();
        if let Some(reply) = handle_command(
            &words,
            &mut state,
            &mut cs,
            &mut camera_request,
            lighting_mode.as_deref_mut(),
            &mut commands,
            content.as_mut(),
            &scene_models,
            &mut transforms,
            &mut images,
        ) {
            state.say(reply);
        }
        // The next command may change the pose, and the cloth moves only at
        // the end of the frame.
        if cs.creator.cloth_waits() {
            state.pending_char_commands.splice(0..0, queued);
            return;
        }
    }
}

/// Interactive Character Preview GUI panel (drawn on the right side in
/// `kjk-studio character` GUI mode, hidden in `--viewer` / `--headless`).
pub(crate) fn character_panel(
    root: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut crate::ui::UiState,
    cs: &mut CharacterState,
    watcher: Option<&mut AssetWatcher>,
) {
    // Error banner across top of viewport whenever a broken save is caught.
    if let Some(ref err) = state.reload_error {
        egui::Panel::top("character_reload_error").show(root, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 110, 95),
                    format!("Reload error (kept previous asset): {err}"),
                );
                if ui.button("Retry (F5)").clicked() {
                    state.manual_reload_requested = true;
                }
            });
        });
    }

    crate::creator::panel(root, state, cs);

    egui::Panel::right("character_preview_panel")
        .default_size(336.0)
        .show(root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Character Studio");
                ui.horizontal(|ui| {
                    if ui.button("Reload (F5)").clicked() {
                        state.manual_reload_requested = true;
                    }
                    let just_copied = cs
                        .repro_copied_at
                        .is_some_and(|t| t.elapsed().as_secs_f32() < 2.0);
                    let copy_btn = if just_copied {
                        egui::Button::new(
                            egui::RichText::new("Copied!")
                                .strong()
                                .color(theme::ON_ACCENT),
                        )
                        .fill(theme::OK)
                    } else {
                        egui::Button::new(egui::RichText::new("Copy Repro").strong())
                    };
                    if ui
                        .add(copy_btn)
                        .on_hover_text(
                            "Copy ultra-condensed KJK-REPRO/1 snapshot (clip, exact frame, camera, proportions & settings) to clipboard (Ctrl+Shift+C). Paste back anytime with Ctrl+V.",
                        )
                        .clicked()
                    {
                        let line = crate::repro::format_repro(cs);
                        state.copied = Some(line);
                        cs.repro_copied_at = Some(Instant::now());
                        state.say("Copied KJK-REPRO/1 snapshot to clipboard.");
                    }
                    if let Some(w) = watcher {
                        ui.checkbox(&mut w.enabled, "Auto-watch");
                    }
                });
                ui.label(
                    egui::RichText::new(format!(
                        "Gen #{} • {:.1} ms ({})",
                        state.reload_generation, state.last_reload_ms, state.last_reload_tier
                    ))
                    .small()
                    .monospace(),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{} tris • {} meshes • {} bones • {} dangly • {} tex ({:.1} MB) • LOD {}",
                        cs.stats.triangles,
                        cs.stats.meshes,
                        cs.stats.bones,
                        cs.stats.dangly_meshes,
                        cs.stats.textures,
                        cs.stats.texture_bytes as f64 / (1024.0 * 1024.0),
                        cs.stats.lod,
                    ))
                    .small(),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("LOD:");
                    for (arg, norm, title) in [
                        ("high", "high", "High"),
                        ("med", "medium", "Med"),
                        ("low", "low", "Low"),
                        ("auto", "auto", "Auto"),
                    ] {
                        let active = cs.lod_override.eq_ignore_ascii_case(norm);
                        if ui.selectable_label(active, title).clicked() {
                            state.pending_commands.push(format!("lod {arg}"));
                        }
                    }
                    if ui.small_button("Triptych").clicked() {
                        state.pending_commands.push("shot triptych".into());
                    }
                });

                ui.separator();
                ui.collapsing("Mannequin & Equipment", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (preset, title) in [
                            (MannequinPreset::Female, "Female"),
                            (MannequinPreset::Male, "Male"),
                        ] {
                            if ui.small_button(title).clicked() {
                                state
                                    .pending_commands
                                    .push(format!("character mannequin {}", preset.label()));
                            }
                        }
                    });
                    let mut field = |label: &str, cmd: &str, value: &mut Option<String>| {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            let mut buf = value.clone().unwrap_or_else(String::new);
                            let resp = ui.text_edit_singleline(&mut buf);
                            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                let trimmed = buf.trim();
                                let arg = if trimmed.is_empty() { "none" } else { trimmed };
                                state
                                    .pending_commands
                                    .push(format!("character {cmd} {arg}"));
                            }
                        });
                    };
                    field("Body:", "body", &mut cs.spec.body);
                    field("Body tex:", "body_tex", &mut cs.spec.body_tex);
                    field("Head:", "head", &mut cs.spec.head);
                    field("Armor:", "armor", &mut cs.spec.armor);
                    field("Headgear:", "headgear", &mut cs.spec.headgear);
                    field("R-Hand:", "rhand", &mut cs.spec.rhand);
                    field("L-Hand:", "lhand", &mut cs.spec.lhand);
                    ui.horizontal(|ui| {
                        ui.label("Hook:");
                        ui.add(
                            egui::TextEdit::singleline(&mut cs.hook_node_input).desired_width(80.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut cs.hook_mdl_input).desired_width(90.0),
                        );
                        if ui.small_button("Attach").clicked() && !cs.hook_node_input.is_empty() {
                            let mdl = if cs.hook_mdl_input.trim().is_empty() {
                                "none"
                            } else {
                                cs.hook_mdl_input.trim()
                            };
                            state.pending_commands.push(format!(
                                "character hook {} {mdl}",
                                cs.hook_node_input.trim()
                            ));
                        }
                    });
                    let mut cmp = cs.compare_vanilla;
                    if ui
                        .checkbox(&mut cmp, "Side-by-side Vanilla Compare")
                        .changed()
                    {
                        state.pending_commands.push(format!(
                            "character compare {}",
                            if cmp { "on" } else { "off" }
                        ));
                    }
                });

                ui.separator();
                draw_animation_section(ui, state, cs);

                if !cs.creator.is_active() {
                    ui.separator();
                    crate::mpfb::draw_mpfb_section(ui, state, cs);
                }

                ui.separator();
                ui.collapsing("Camera & Stage", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for preset in [
                            "front", "back", "flank", "face", "eyes", "macro", "mouth", "nape",
                            "hips",
                        ] {
                            if ui.small_button(preset).clicked() {
                                state
                                    .pending_commands
                                    .push(format!("camera preset {preset}"));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.small_button("Enhanced").clicked() {
                            state.pending_commands.push("lighting enhanced".into());
                        }
                        if ui.small_button("Classic").clicked() {
                            state.pending_commands.push("lighting classic".into());
                        }
                    });
                    ui.horizontal(|ui| {
                        for set in light_sets::all() {
                            let on = cs.light_set == set.name;
                            if ui.selectable_label(on, set.label).clicked() && !on {
                                state
                                    .pending_commands
                                    .push(format!("light_set {}", set.name));
                            }
                        }
                    });
                    let mut yaw = cs.light_yaw_deg;
                    let resp = ui.add(
                        egui::Slider::new(&mut yaw, 0.0..=360.0)
                            .text("Light yaw")
                            .suffix("°"),
                    );
                    if resp.changed() {
                        cs.light_yaw_deg = yaw;
                    }
                    if resp.drag_stopped() || (resp.lost_focus() && resp.changed()) {
                        state.pending_commands.push(format!("light_yaw {yaw:.1}"));
                    }
                    ui.horizontal(|ui| {
                        ui.label("Stage:");
                        ui.add(
                            egui::TextEdit::singleline(&mut cs.stage_input)
                                .hint_text(&cs.stage)
                                .desired_width(110.0),
                        );
                        if ui.small_button("Load").clicked() && !cs.stage_input.trim().is_empty() {
                            state
                                .pending_commands
                                .push(format!("stage {}", cs.stage_input.trim()));
                        }
                        if ui.small_button("Neutral").clicked() {
                            state.pending_commands.push("stage neutral".into());
                        }
                    });
                });

                ui.separator();
                ui.collapsing("Physics & Diagnostics", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for imp in ["spin", "hop", "shake"] {
                            if ui.small_button(imp).clicked() {
                                state
                                    .pending_commands
                                    .push(format!("physics impulse {imp}"));
                            }
                        }
                        if ui.small_button("Reset").clicked() {
                            state.pending_commands.push("physics reset".into());
                        }
                    });
                    ui.add(egui::Slider::new(&mut cs.wind_x, -5.0..=5.0).text("Wind X"));
                    ui.horizontal_wrapped(|ui| {
                        for mode in ["off", "wireframe", "bones", "dangly", "capsules"] {
                            if ui.small_button(mode).clicked() {
                                state.pending_commands.push(format!("debug {mode}"));
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for ch in [
                            "albedo",
                            "normal",
                            "roughness",
                            "metalness",
                            "cavity",
                            "coat",
                        ] {
                            if ui.small_button(ch).clicked() {
                                state.pending_commands.push(format!("debug channel {ch}"));
                            }
                        }
                    });
                    ui.separator();
                    ui.label(egui::RichText::new("Shader Look-Dev").small().strong());
                    ui.horizontal_wrapped(|ui| {
                        for (id, cmd, label) in [
                            (8u32, "clay", "Clay"),
                            (1, "diffuse", "Diffuse"),
                            (2, "specular", "Specular"),
                            (3, "skin_mask", "Skin Mask"),
                            (4, "roughness", "Roughness"),
                            (5, "cavity", "Cavity"),
                            (6, "tangent_rejected", "Tangent Rej"),
                            (7, "final_normal", "Final Normal"),
                            (9, "shadows", "Shadows"),
                        ] {
                            let active = matches!(cs.debug, DebugMode::Shader(cur, _) if cur == id);
                            if ui.selectable_label(active, label).clicked() {
                                if active {
                                    state.pending_commands.push("debug off".into());
                                } else {
                                    state.pending_commands.push(format!("debug {cmd}"));
                                }
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let mut ss = cs.self_shadow;
                        if ui.checkbox(&mut ss, "Self-Shadow").changed() {
                            state.pending_commands.push(format!(
                                "debug self_shadow {}",
                                if ss { "on" } else { "off" }
                            ));
                        }
                        let mut ibl = cs.studio_ibl;
                        if ui.checkbox(&mut ibl, "Studio IBL").changed() {
                            state.pending_commands.push(format!(
                                "debug studio_ibl {}",
                                if ibl { "on" } else { "off" }
                            ));
                        }
                    });
                    let mut fov = cs.fov_deg;
                    if ui
                        .add(
                            egui::Slider::new(&mut fov, 18.0..=60.0)
                                .text("Lens FOV")
                                .suffix("°"),
                        )
                        .changed()
                    {
                        state.pending_commands.push(format!("camera fov {fov:.1}"));
                    }
                });
            });
        });

    // Update the 3D viewport rect (excluding the side panel & error banner) and
    // track whether the mouse pointer is over the 3D viewport so sidebar
    // scrolling and slider dragging never zoom or rotate the character!
    ui_state.viewport = root.available_rect_before_wrap();
    cs.pointer_in_viewport = crate::ui::pointer_over_3d_viewport(
        root.ctx(),
        ui_state.viewport,
        root.ctx().pointer_hover_pos(),
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_repro_snapshot(
    snap: crate::repro::ReproSnapshot,
    state: &mut EditorState,
    cs: &mut CharacterState,
    camera_request: &mut console::CameraRequest,
    commands: &mut Commands,
    content: Option<&mut ResMut<SceneContent>>,
    scene_models: &Query<(Entity, &SceneModel)>,
    transforms: &mut Query<&mut Transform>,
) -> String {
    let mut needs_reload = false;
    if let Some(app) = snap.appearance
        && cs.spec.appearance != Some(app)
    {
        cs.spec.appearance = Some(app);
        needs_reload = true;
    }
    if let Some(ref armor) = snap.armor
        && cs.spec.armor.as_deref() != Some(armor.as_str())
    {
        cs.spec.armor = Some(armor.clone());
        needs_reload = true;
    }
    if let Some(ref rhand) = snap.rhand
        && cs.spec.rhand.as_deref() != Some(rhand.as_str())
    {
        cs.spec.rhand = Some(rhand.clone());
        needs_reload = true;
    }
    if let Some(ref lhand) = snap.lhand
        && cs.spec.lhand.as_deref() != Some(lhand.as_str())
    {
        cs.spec.lhand = Some(lhand.clone());
        needs_reload = true;
    }
    if needs_reload {
        if let Some(is_fem) = snap.is_female {
            cs.mpfb.active_female = is_fem;
        }
        cs.pending_repro = Some(snap);
        cs.ask_reload(PendingAction::CharacterOnly);
        return "ok: repro switching character and applying snapshot".into();
    }
    apply_repro_now(
        &snap,
        state,
        cs,
        camera_request,
        commands,
        content,
        scene_models,
        transforms,
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_repro_now(
    snap: &crate::repro::ReproSnapshot,
    state: &mut EditorState,
    cs: &mut CharacterState,
    camera_request: &mut console::CameraRequest,
    commands: &mut Commands,
    content: Option<&mut ResMut<SceneContent>>,
    scene_models: &Query<(Entity, &SceneModel)>,
    transforms: &mut Query<&mut Transform>,
) -> String {
    crate::repro::apply_recipe_and_view(cs, snap);

    // Apply exact camera orbit + FOV immediately.
    camera_request.0 = Some(orbit_to_camera_pose_fov(
        cs.orbit_target,
        cs.orbit_distance,
        cs.orbit_yaw_deg,
        cs.orbit_pitch_deg,
        cs.fov_deg,
    ));

    // Queue secondary lighting / LOD / debug switches only when they differ.
    if let Some(lyaw) = snap.light_yaw
        && (cs.light_yaw_deg - lyaw).abs() > 0.05
    {
        state.pending_commands.push(format!("light_yaw {lyaw:.1}"));
    }
    if let Some(set) = &snap.light_set
        && !cs.light_set.eq_ignore_ascii_case(set)
    {
        state.pending_commands.push(format!("light_set {set}"));
    }
    if let Some(ss) = snap.self_shadow
        && cs.self_shadow != ss
    {
        state.pending_commands.push(format!(
            "debug self_shadow {}",
            if ss { "on" } else { "off" }
        ));
    }
    if let Some(ibl) = snap.studio_ibl
        && cs.studio_ibl != ibl
    {
        state.pending_commands.push(format!(
            "debug studio_ibl {}",
            if ibl { "on" } else { "off" }
        ));
    }
    if let Some(ref lod) = snap.lod
        && !cs.lod_override.eq_ignore_ascii_case(lod)
    {
        state.pending_commands.push(format!("lod {lod}"));
    }
    if let Some(ref dbg) = snap.debug {
        let cur = match &cs.debug {
            DebugMode::Off => "off",
            DebugMode::Wireframe => "wireframe",
            DebugMode::Bones => "bones",
            DebugMode::Dangly => "dangly",
            DebugMode::Capsules => "capsules",
            DebugMode::Channel(ch) => ch.as_str(),
            DebugMode::Shader(_, name) => name,
        };
        if !cur.eq_ignore_ascii_case(dbg) {
            let cmd = match dbg.as_str() {
                "albedo" | "normal" | "roughness" | "metalness" | "cavity" | "coat" => {
                    format!("debug channel {dbg}")
                }
                other => format!("debug {other}"),
            };
            state.pending_commands.push(cmd);
        }
    }

    // Apply exact clip paused at the reported timestamp so the bug frame is locked.
    cs.reel.active = false;
    cs.pending_reel_clip = None;
    cs.resumes_clip = false;
    cs.clip_speed = snap.speed;
    cs.clip_time = snap.time_s;
    cs.clip_playing = false;

    let Some(content) = content else {
        return "repro apply: no scene loaded".into();
    };
    let scene = &mut *content.bypass_change_detection().0;
    match apply_clip_live(
        commands,
        &state.setup.resolver,
        cs,
        &snap.clip,
        scene,
        scene_models,
        transforms,
    ) {
        Ok(msg) => format!(
            "ok: repro applied ({msg} @ {:.3}s, f={}, cam d={:.2} y={:.1} p={:.1})",
            snap.time_s, snap.frame_30fps, cs.orbit_distance, cs.orbit_yaw_deg, cs.orbit_pitch_deg
        ),
        Err(why) => format!(
            "repro applied view/morphs, clip '{}' error: {why}",
            snap.clip
        ),
    }
}

/// Renders the high-UX `"Animation & Action Reel"` section in the Character
/// Studio sidebar: Now Playing + scrubber, one-click Showcase Reels, slow-mo
/// speed presets, natural-language search with dual human-name + raw-ID rows,
/// and collapsible `.lip` voice preview.
fn draw_animation_section(ui: &mut egui::Ui, state: &mut EditorState, cs: &mut CharacterState) {
    egui::CollapsingHeader::new("Animation & Action Reel")
        .id_salt("character_animation_action_reel")
        .default_open(true)
        .show(ui, |ui| {
            // --- 1. Now Playing card + interactive timeline scrubber ---
            let active_id = cs.active_clip.as_deref().unwrap_or("rest").to_string();
            let active_title = cs.active_clip_title();
            let active_source = cs
                .active_clip_meta()
                .map_or(ClipSource::Rest, |m| m.source);
            let active_len = cs.active_clip_len;

            egui::Frame::group(ui.style())
                .fill(theme::BACKGROUND)
                .stroke(egui::Stroke::new(1.0, theme::DIVIDER))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(&active_title)
                            .strong()
                            .color(theme::TEXT),
                    );
                    ui.horizontal(|ui| {
                        let badge_color = match active_source {
                            ClipSource::JediAcademy => theme::OK,
                            ClipSource::Kotor => theme::TEXT_DIM,
                            ClipSource::Rest => theme::TEXT_DIM,
                        };
                        ui.label(
                            egui::RichText::new(active_source.badge())
                                .small()
                                .monospace()
                                .color(badge_color),
                        );
                        ui.label(
                            egui::RichText::new(&active_id)
                                .small()
                                .monospace()
                                .color(theme::TEXT_DIM),
                        );
                        if active_len > 0.01 {
                            let phase = cs.clip_time.rem_euclid(active_len);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{phase:.2}s / {active_len:.2}s"
                                        ))
                                        .small()
                                        .monospace()
                                        .color(theme::TEXT_DIM),
                                    );
                                },
                            );
                        }
                    });
                    if active_len > 0.01 {
                        let mut phase = cs.clip_time.rem_euclid(active_len);
                        ui.horizontal(|ui| {
                            if ui
                                .small_button("-1f")
                                .on_hover_text("Step back 1 frame (1/30 s)")
                                .clicked()
                            {
                                cs.clip_playing = false;
                                cs.clip_time = (phase - 1.0 / 30.0).rem_euclid(active_len);
                            }
                            let scrub = ui.add(
                                egui::Slider::new(&mut phase, 0.0..=active_len)
                                    .show_value(false),
                            );
                            if scrub.changed() {
                                cs.clip_playing = false;
                                cs.clip_time = phase;
                            }
                            if ui
                                .small_button("+1f")
                                .on_hover_text("Step forward 1 frame (1/30 s)")
                                .clicked()
                            {
                                cs.clip_playing = false;
                                cs.clip_time = (phase + 1.0 / 30.0).rem_euclid(active_len);
                            }
                            let just_copied = cs
                                .repro_copied_at
                                .is_some_and(|t| t.elapsed().as_secs_f32() < 2.0);
                            let btn = if just_copied {
                                egui::Button::new(
                                    egui::RichText::new("Copied!")
                                        .small()
                                        .strong()
                                        .color(theme::ON_ACCENT),
                                )
                                .fill(theme::OK)
                            } else {
                                egui::Button::new(egui::RichText::new("Copy").small())
                            };
                            if ui
                                .add(btn)
                                .on_hover_text(
                                    "Copy exact clip, keyframe, camera angle & proportions (Ctrl+Shift+C)",
                                )
                                .clicked()
                            {
                                let line = crate::repro::format_repro(cs);
                                state.copied = Some(line);
                                cs.repro_copied_at = Some(Instant::now());
                                state.say("Copied KJK-REPRO/1 snapshot to clipboard.");
                            }
                        });
                    }
                });

            ui.add_space(4.0);

            // --- 2. Curated Showcase Reel controls ---
            ui.horizontal(|ui| {
                let reel_btn = if cs.reel.active {
                    egui::Button::new(
                        egui::RichText::new("Stop Reel")
                            .strong()
                            .color(theme::ON_ACCENT),
                    )
                    .fill(theme::WARN)
                } else {
                    egui::Button::new(
                        egui::RichText::new(format!("Play {} Reel", cs.reel.preset.label()))
                            .strong()
                            .color(theme::ON_ACCENT),
                    )
                    .fill(theme::ACCENT)
                };
                if ui
                    .add(reel_btn)
                    .on_hover_text(
                        "Automatically cycle curated combat, locomotion, and stance moves so you can orbit and inspect the character in motion",
                    )
                    .clicked()
                {
                    if cs.reel.active {
                        state.pending_commands.push("clip reel stop".into());
                    } else {
                        state
                            .pending_commands
                            .push(format!("clip reel {}", cs.reel.preset.key()));
                    }
                }
                if ui
                    .small_button("Prev")
                    .on_hover_text("Previous move in showcase reel")
                    .clicked()
                {
                    state.pending_commands.push("clip reel prev".into());
                }
                if ui
                    .small_button("Next")
                    .on_hover_text("Next move in showcase reel")
                    .clicked()
                {
                    state.pending_commands.push("clip reel next".into());
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Reel:").small().color(theme::TEXT_DIM));
                for &preset in ReelPreset::ALL {
                    let selected = cs.reel.preset == preset;
                    if ui.selectable_label(selected, preset.label()).clicked() {
                        cs.reel.preset = preset;
                        if cs.reel.active {
                            state
                                .pending_commands
                                .push(format!("clip reel {}", preset.key()));
                        }
                    }
                }
            });

            if cs.reel.active && !cs.reel.steps.is_empty() {
                let idx = cs.reel.index + 1;
                let total = cs.reel.steps.len();
                let (step_badge, step_title) = cs
                    .reel
                    .current_step()
                    .map_or(("", ""), |s| (s.source.badge(), s.title.as_str()));
                ui.label(
                    egui::RichText::new(format!("Reel {idx}/{total} [{step_badge}] • {step_title}"))
                        .small()
                        .color(theme::OK),
                );
                ui.add(
                    egui::ProgressBar::new(cs.reel.progress())
                        .desired_height(4.0)
                        .fill(theme::OK),
                );
            }

            ui.add_space(4.0);

            // --- 3. Playback & Slow-Motion controls ---
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(if cs.clip_playing { "Pause" } else { "Play" })
                    .clicked()
                {
                    cs.clip_playing = !cs.clip_playing;
                }
                for (speed, label) in [
                    (0.10_f32, "0.1x"),
                    (0.25, "0.25x"),
                    (0.50, "0.5x"),
                    (1.00, "1x"),
                    (1.50, "1.5x"),
                ] {
                    let active = (cs.clip_speed - speed).abs() < 0.02;
                    if ui
                        .selectable_label(active, label)
                        .on_hover_text(format!("Set playback speed to {label}"))
                        .clicked()
                    {
                        cs.clip_speed = speed;
                        cs.clip_playing = true;
                    }
                }
            });
            ui.add(
                egui::Slider::new(&mut cs.clip_speed, 0.05..=2.5)
                    .text("Speed")
                    .suffix("x")
                    .fixed_decimals(2),
            );

            // --- 4. Quick Jump poses (verified real IDs, single crisp row) ---
            ui.horizontal_wrapped(|ui| {
                for (id, label) in [
                    ("rest", "Rest"),
                    ("pause1", "Idle"),
                    ("walk", "Walk"),
                    ("run", "Run"),
                    ("g2w1", "Draw"),
                    ("c2a1", "Slash"),
                ] {
                    let active = active_id.eq_ignore_ascii_case(id);
                    if ui
                        .selectable_label(active, label)
                        .on_hover_text(format!("Play {label} [{id}]"))
                        .clicked()
                    {
                        state.pending_commands.push(format!("clip {id}"));
                    }
                }
            });

            ui.add_space(4.0);

            // --- 5. Natural-Language Search + Category Filter Chips ---
            ui.horizontal(|ui| {
                let clear_w = if cs.clip_filter.is_empty() { 0.0 } else { 26.0 };
                ui.add(
                    egui::TextEdit::singleline(&mut cs.clip_filter)
                        .hint_text("Search: draw, slash, strafe, stab, run, c2a1...")
                        .desired_width((ui.available_width() - clear_w).max(120.0)),
                );
                if !cs.clip_filter.is_empty()
                    && ui
                        .small_button("x")
                        .on_hover_text("Clear search")
                        .clicked()
                {
                    cs.clip_filter.clear();
                }
            });

            ui.horizontal_wrapped(|ui| {
                for &cat in AnimCategory::UI_TABS {
                    let selected = cs.clip_category == cat;
                    if ui
                        .selectable_label(selected, cat.chip_label())
                        .on_hover_text(cat.display_name())
                        .clicked()
                    {
                        cs.clip_category = cat;
                    }
                }
                if cs.ja_available {
                    let selected = cs.clip_category == AnimCategory::JediAcademy;
                    if ui
                        .selectable_label(selected, AnimCategory::JediAcademy.chip_label())
                        .on_hover_text("Show Jedi Academy retargeted combat & movement clips")
                        .clicked()
                    {
                        cs.clip_category = AnimCategory::JediAcademy;
                    }
                }
            });

            // Filter and rank catalog entries by relevance.
            let query_low = cs.clip_filter.to_ascii_lowercase();
            let mut matches: Vec<(u8, usize)> = cs
                .clip_catalog
                .iter()
                .enumerate()
                .filter(|(_, meta)| match cs.clip_category {
                    AnimCategory::All => true,
                    AnimCategory::JediAcademy => meta.source == ClipSource::JediAcademy,
                    cat => meta.category == cat,
                })
                .filter_map(|(i, meta)| meta.match_score(&query_low).map(|score| (score, i)))
                .collect();
            matches.sort_by(|&(sa, ia), &(sb, ib)| {
                sa.cmp(&sb).then_with(|| {
                    let a = &cs.clip_catalog[ia];
                    let b = &cs.clip_catalog[ib];
                    a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id))
                })
            });

            ui.label(
                egui::RichText::new(format!(
                    "{} of {} animations{}",
                    matches.len(),
                    cs.clip_catalog.len(),
                    if cs.ja_available {
                        " (KOTOR + JA)"
                    } else {
                        " (KOTOR)"
                    }
                ))
                .small()
                .color(theme::TEXT_DIM),
            );

            // --- 6. Dual-Label Scrollable Animation List ---
            let mut clicked_clip: Option<String> = None;
            egui::ScrollArea::vertical()
                .id_salt("clip_browser_scroll")
                .max_height(215.0)
                .show(ui, |ui| {
                    if matches.is_empty() {
                        ui.label(
                            egui::RichText::new("No matching animations. Try 'draw', 'slash', 'run', 'strafe', or clear filters.")
                                .small()
                                .color(theme::TEXT_DIM),
                        );
                    }
                    for &(_, idx) in &matches {
                        let meta = &cs.clip_catalog[idx];
                        let is_active = active_id.eq_ignore_ascii_case(&meta.id);
                        let row_fill = if is_active {
                            theme::RAISED
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let row_stroke = if is_active {
                            egui::Stroke::new(1.0, theme::ACCENT)
                        } else {
                            egui::Stroke::NONE
                        };
                        let resp = egui::Frame::new()
                            .fill(row_fill)
                            .stroke(row_stroke)
                            .corner_radius(egui::CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    egui::RichText::new(&meta.title)
                                        .strong()
                                        .color(if is_active {
                                            theme::ACCENT
                                        } else {
                                            theme::TEXT
                                        }),
                                );
                                ui.horizontal(|ui| {
                                    if meta.source == ClipSource::JediAcademy {
                                        ui.label(
                                            egui::RichText::new("JA")
                                                .small()
                                                .monospace()
                                                .color(theme::OK),
                                        );
                                    }
                                    ui.label(
                                        egui::RichText::new(&meta.id)
                                            .small()
                                            .monospace()
                                            .color(theme::TEXT_DIM),
                                    );
                                    if meta.length_s > 0.01 {
                                        ui.label(
                                            egui::RichText::new(format!("• {:.2}s", meta.length_s))
                                                .small()
                                                .color(theme::TEXT_DIM),
                                        );
                                    }
                                    if let Some(weapon) = meta.weapon_tag {
                                        ui.label(
                                            egui::RichText::new(format!("• {weapon}"))
                                                .small()
                                                .color(theme::TEXT_DIM),
                                        );
                                    }
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let resp = resp.on_hover_ui(|ui| {
                            ui.label(egui::RichText::new(&meta.title).strong());
                            ui.label(
                                egui::RichText::new(format!(
                                    "ID: {}  |  Source: {}  |  Category: {}",
                                    meta.id,
                                    meta.source.badge(),
                                    meta.category.display_name()
                                ))
                                .small()
                                .monospace(),
                            );
                            if let Some(ref desc) = meta.official_desc {
                                ui.label(egui::RichText::new(format!("2DA / Info: {desc}")).small());
                            }
                            if meta.length_s > 0.01 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Duration: {:.2} s ({})",
                                        meta.length_s,
                                        if meta.is_loop { "loop" } else { "one-shot" }
                                    ))
                                    .small(),
                                );
                            }
                        });
                        if resp.clicked() {
                            clicked_clip = Some(meta.id.clone());
                        }
                    }
                });
            if let Some(clip_id) = clicked_clip {
                state.pending_commands.push(format!("clip {clip_id}"));
            }

            // --- 7. Speech / Lip-Sync preview (nested neatly) ---
            ui.add_space(4.0);
            ui.collapsing("Voice / Lip-Sync (.lip)", |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut cs.talk_input)
                            .hint_text("VO resref (.lip/.wav)")
                            .desired_width(150.0),
                    );
                    if ui.small_button("Talk").clicked() && !cs.talk_input.trim().is_empty() {
                        state
                            .pending_commands
                            .push(format!("talk {}", cs.talk_input.trim()));
                    }
                });
                if let Some(ref mut speech) = cs.speech {
                    ui.label(
                        egui::RichText::new(format!("Line: {}", speech.vo_resref)).small(),
                    );
                    let mut coart = speech.coarticulation;
                    if ui.checkbox(&mut coart, "Speech coarticulation").changed() {
                        speech.coarticulation = coart;
                    }
                    let len = speech.lip.length.max(0.01);
                    if ui
                        .add(egui::Slider::new(&mut speech.time, 0.0..=len).text("Line (s)"))
                        .dragged()
                    {
                        speech.playing = false;
                    }
                }
            });
        });
}

/// Builds an ephemeral in-memory `Install` mounting either `--mod <dir>` or
/// `--profile <profile.toml>` without touching the game install or creating any
/// `studio/projects/<module>/` folder!
pub(crate) fn open_character_install(
    game: Game,
    mod_folders: &[PathBuf],
    profile_path: Option<&Path>,
) -> Result<(Arc<kjk_game::installs::Install>, Vec<PathBuf>), String> {
    let discovery = kjk_game::discover();
    let cache = store::Store::open()
        .unwrap_or_else(|| store::Store::at(std::env::temp_dir().join("kjk-studio-char-store")));
    let (loaded, watch_dirs) = if let Some(path) = profile_path {
        let loaded = kjk_game::profile::LoadedProfile::from_file(path)
            .map_err(|err| format!("profile {}: {err}", path.display()))?;
        let mut dirs: Vec<PathBuf> = loaded
            .profile
            .layers
            .iter()
            .filter(|l| l.enabled && l.kind == vfs::profile::LayerKind::ModFolder)
            .filter_map(|l| l.path.as_deref().map(PathBuf::from))
            .collect();
        dirs.extend(mod_folders.iter().cloned());
        (Some(loaded), dirs)
    } else if !mod_folders.is_empty() {
        let mut toml = format!(
            "schema_version = 1\nname = \"studio-character\"\ngame = \"{}\"\n",
            game.key()
        );
        for (i, dir) in mod_folders.iter().enumerate() {
            let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            let name = abs
                .file_name()
                .and_then(|n| n.to_str())
                .map_or_else(|| format!("mod-{i}"), ToString::to_string);
            toml.push_str(&format!(
                "\n[[layers]]\nname = {:?}\nkind = \"mod_folder\"\npath = {:?}\n",
                name,
                abs.to_string_lossy()
            ));
        }
        let profile = vfs::profile::Profile::from_toml(&toml)
            .map_err(|err| format!("ephemeral character profile: {err}"))?;
        let loaded = kjk_game::profile::LoadedProfile::from_profile(profile, None)
            .map_err(|err| format!("ephemeral character profile: {err}"))?;
        (Some(loaded), mod_folders.to_vec())
    } else {
        (None, Vec::new())
    };

    let install = match loaded {
        Some(loaded) => kjk_game::installs::open_with_profile_in_store_with_ja(
            &discovery,
            game,
            &loaded,
            None,
            &cache,
            discovery.get(Game::JediAcademy),
        )?,
        None => kjk_game::installs::open(&discovery, game)?,
    };
    Ok((install, watch_dirs))
}

/// System: drives an active 3-angle `shot triptych` capture (`yaw+0°`, `yaw+35°`, `yaw+90°`).
/// Waits until any pending reload finishes, captures each panel one at a time,
/// waits for `pictures.outcome(ticket)` so the PNG is guaranteed written to disk,
/// restores the prior camera pose, stitches the 3 panels into `W x H`, and updates
/// `state.pictures` and `cs.last_triptych`.
pub(crate) fn tick_triptych(
    mut state: ResMut<EditorState>,
    mut cs: ResMut<CharacterState>,
    mut camera_request: ResMut<console::CameraRequest>,
    mut pictures: ResMut<console::Pictures>,
) {
    if cs.pending_reload.is_some() || !cs.initial_entities_bound {
        return;
    }
    let Some(mut trip) = cs.triptych.take() else {
        return;
    };

    const YAW_OFFSETS: [f32; 3] = [0.0, 35.0, 90.0];

    match trip.pending_ticket {
        None => {
            let yaw = (trip.saved_yaw_deg + YAW_OFFSETS[trip.step]).rem_euclid(360.0);
            cs.orbit_target = trip.saved_target;
            cs.orbit_distance = trip.saved_distance;
            cs.orbit_yaw_deg = yaw;
            cs.orbit_pitch_deg = trip.saved_pitch_deg;
            camera_request.0 = Some(orbit_to_camera_pose_fov(
                cs.orbit_target,
                cs.orbit_distance,
                cs.orbit_yaw_deg,
                cs.orbit_pitch_deg,
                cs.fov_deg,
            ));
            let ticket = pictures.ask(console::PictureRequest {
                path: trip.panel_paths[trip.step].clone(),
                of: None,
                size: Some(trip.panel_size),
                settle: console::Settle::View,
            });
            state.panels.bare.push(ticket);
            trip.pending_ticket = Some(ticket);
            cs.triptych = Some(trip);
        }
        Some(ticket) => {
            let Some(outcome) = pictures.outcome(ticket) else {
                // Still rendering or writing this panel PNG to disk.
                cs.triptych = Some(trip);
                return;
            };
            if let Some(err) = outcome.error {
                restore_triptych_camera(&mut cs, &trip, &mut camera_request);
                cleanup_triptych_panels(&trip.panel_paths);
                let msg = format!("triptych panel {} failed: {err}", trip.step);
                cs.last_triptych = Some(format!("error: {msg}"));
                state.pictures.push(console::Outcome {
                    path: trip.out_path,
                    error: Some(msg.clone()),
                    note: Some("triptych".into()),
                });
                state.say(msg);
                return;
            }
            trip.step += 1;
            trip.pending_ticket = None;
            if trip.step < 3 {
                // Queue next angle on the next frame (stays busy!).
                cs.triptych = Some(trip);
                return;
            }
            // All 3 panels are written to disk: restore camera and stitch!
            restore_triptych_camera(&mut cs, &trip, &mut camera_request);
            match stitch_triptych_png(&trip.panel_paths, &trip.out_path, trip.final_size) {
                Ok(()) => {
                    cleanup_triptych_panels(&trip.panel_paths);
                    let out_path_str = trip.out_path.display().to_string();
                    cs.last_triptych = Some(out_path_str.clone());
                    state.pictures.push(console::Outcome {
                        path: trip.out_path,
                        error: None,
                        note: Some("triptych".into()),
                    });
                    info!(
                        target: "studio",
                        "stitched triptych {} ({}x{})",
                        out_path_str,
                        trip.final_size.0,
                        trip.final_size.1
                    );
                }
                Err(why) => {
                    cleanup_triptych_panels(&trip.panel_paths);
                    cs.last_triptych = Some(format!("error: {why}"));
                    state.pictures.push(console::Outcome {
                        path: trip.out_path,
                        error: Some(why.clone()),
                        note: Some("triptych".into()),
                    });
                    state.say(format!("Triptych stitch failed: {why}"));
                }
            }
        }
    }
}

fn restore_triptych_camera(
    cs: &mut CharacterState,
    trip: &TriptychCapture,
    camera_request: &mut console::CameraRequest,
) {
    cs.orbit_target = trip.saved_target;
    cs.orbit_distance = trip.saved_distance;
    cs.orbit_yaw_deg = trip.saved_yaw_deg;
    cs.orbit_pitch_deg = trip.saved_pitch_deg;
    camera_request.0 = Some(orbit_to_camera_pose_fov(
        cs.orbit_target,
        cs.orbit_distance,
        cs.orbit_yaw_deg,
        cs.orbit_pitch_deg,
        cs.fov_deg,
    ));
}

fn cleanup_triptych_panels(paths: &[PathBuf; 3]) {
    for p in paths {
        let _ = std::fs::remove_file(p);
    }
}

fn stitch_triptych_png(
    panels: &[PathBuf; 3],
    out_path: &Path,
    (final_w, final_h): (u32, u32),
) -> Result<(), String> {
    let base_w = (final_w / 3).max(1);
    let widths = [base_w, base_w, final_w.saturating_sub(base_w * 2).max(1)];
    let mut canvas = image::RgbaImage::new(final_w, final_h);
    let mut x_off = 0u32;
    for (i, path) in panels.iter().enumerate() {
        let img = image::open(path)
            .map_err(|e| format!("reading panel {} ({}): {e}", i, path.display()))?
            .to_rgba8();
        let target_w = widths[i];
        let panel = if img.width() == target_w && img.height() == final_h {
            img
        } else {
            image::imageops::resize(
                &img,
                target_w,
                final_h,
                image::imageops::FilterType::Lanczos3,
            )
        };
        image::imageops::overlay(&mut canvas, &panel, i64::from(x_off), 0);
        x_off += target_w;
    }
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    canvas
        .save(out_path)
        .map_err(|e| format!("writing {}: {e}", out_path.display()))
}

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;
    use asset_odyssey::model::SkinIr;

    fn node(name: &str, parent: Option<usize>, animated: bool) -> NodeIr {
        NodeIr {
            name: name.to_string(),
            parent,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated,
        }
    }

    fn mesh(node: usize, joints: Option<Vec<usize>>) -> MeshIr {
        let skinned = joints.is_some();
        let skin = joints.map(|j| SkinIr {
            joints: j,
            inverse_binds: Vec::new(),
            rest_inverse_binds: Vec::new(),
            vertex_joints: Vec::new(),
            vertex_weights: Vec::new(),
        });
        MeshIr {
            node,
            positions: Vec::new(),
            normals: Vec::new(),
            uv1: Vec::new(),
            uv2: Vec::new(),
            indices: Vec::new(),
            texture: None,
            lightmap: None,
            transparency_hint: 0,
            skinned,
            shadow: false,
            self_illum: [0.0; 3],
            alpha: 1.0,
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            uv_scroll: None,
            skin,
            dangly: None,
            referenced: false,
        }
    }

    fn model(nodes: Vec<NodeIr>, meshes: Vec<MeshIr>, lights: Vec<LightIr>) -> ModelIr {
        ModelIr {
            name: "test".to_string(),
            supermodel: None,
            nodes,
            meshes,
            lights,
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: false,
            refusals: Vec::new(),
            folded: Vec::new(),
            face: None,
        }
    }

    fn kind_of(ir: &ModelIr, kinds: &[DebugBoneKind], name: &str) -> DebugBoneKind {
        let idx = ir
            .nodes
            .iter()
            .position(|n| n.name == name)
            .unwrap_or_else(|| panic!("missing node {name}"));
        kinds[idx]
    }

    pub fn bones_body_filters_origin_vfx_and_skin_carriers() {
        let nodes = vec![
            node("p_carthba", None, true),         // 0
            node("cutscenedummy", Some(0), true),  // 1
            node("rootdummy", Some(1), true),      // 2
            node("torso_g", Some(2), true),        // 3
            node("torsoupr_g", Some(3), true),     // 4
            node("rcollar_dum", Some(4), true),    // 5
            node("rcollar_g", Some(5), true),      // 6
            node("rhand_g", Some(6), true),        // 7
            node("rhand", Some(7), true),          // 8
            node("headhook", Some(4), true),       // 9
            node("impact", Some(4), true),         // 10
            node("pelvis_g", Some(2), true),       // 11
            node("lthigh_g", Some(11), true),      // 12
            node("mpfb_body_skin", Some(2), true), // 13
            node("RArm", Some(0), true),           // 14
            node("lightsaberhook", Some(0), true), // 15
            node("deflecthook", Some(0), true),    // 16
            node("freelookhook", Some(0), true),   // 17
            node("camerahook", Some(0), true),     // 18
            node("headconjure", Some(0), true),    // 19
            node("handconjure", Some(0), true),    // 20
            node("impact_bolt", Some(0), true),    // 21
        ];
        let meshes = vec![
            mesh(13, Some(vec![3, 4, 6, 7, 11, 12])),
            mesh(14, Some(vec![6, 7])),
        ];
        let ir = model(nodes, meshes, Vec::new());
        let kinds = classify_debug_bones(&ir);

        for skipped in [
            "p_carthba",
            "cutscenedummy",
            "impact",
            "mpfb_body_skin",
            "RArm",
            "lightsaberhook",
            "deflecthook",
            "freelookhook",
            "camerahook",
            "headconjure",
            "handconjure",
            "impact_bolt",
        ] {
            assert_eq!(
                kind_of(&ir, &kinds, skipped),
                DebugBoneKind::Skip,
                "{skipped} should be skipped"
            );
        }

        assert_eq!(
            kind_of(&ir, &kinds, "rootdummy"),
            DebugBoneKind::Bone {
                draw_parent_line: false
            }
        );
        for bone in [
            "torso_g",
            "torsoupr_g",
            "rcollar_dum",
            "rcollar_g",
            "rhand_g",
            "pelvis_g",
            "lthigh_g",
        ] {
            assert_eq!(
                kind_of(&ir, &kinds, bone),
                DebugBoneKind::Bone {
                    draw_parent_line: true
                },
                "{bone} should be drawn with parent line"
            );
        }
        assert_eq!(
            kind_of(&ir, &kinds, "headhook"),
            DebugBoneKind::Hook {
                draw_parent_line: true
            }
        );
        assert_eq!(
            kind_of(&ir, &kinds, "rhand"),
            DebugBoneKind::Hook {
                draw_parent_line: true
            }
        );
    }

    pub fn bones_head_skips_high_offset_skin_meshes_and_static_stubs() {
        let nodes = vec![
            node("p_carthh", None, false),         // 0
            node("cutscenedummy", Some(0), false), // 1
            node("rootdummy", Some(1), false),     // 2
            node("torso_g", Some(2), false),       // 3
            node("torsoupr_g", Some(3), false),    // 4
            node("necklwr_g", Some(4), false),     // 5
            node("neck_g", Some(5), true),         // 6
            node("hturn_g", Some(6), true),        // 7
            node("head_g", Some(7), true),         // 8
            node("talkdummy", Some(8), true),      // 9
            node("f_jaw_g", Some(9), true),        // 10
            node("eyela", Some(8), true),          // 11
            node("mpfb_hair", Some(8), true),      // 12
            node("gogglehook", Some(8), true),     // 13
            node("maskhook", Some(8), true),       // 14
            node("head", Some(0), false),          // 15
            node("tongue", Some(0), false),        // 16
        ];
        // Include `head` (15) in its own skin.joints to verify unweighted-vertex fallback filtering.
        let meshes = vec![
            mesh(15, Some(vec![5, 6, 8, 10, 15])),
            mesh(16, Some(vec![8, 10])),
            mesh(11, None),
            mesh(12, None),
        ];
        let ir = model(nodes, meshes, Vec::new());
        let kinds = classify_debug_bones(&ir);

        for skipped in [
            "p_carthh",
            "cutscenedummy",
            "rootdummy",
            "torso_g",
            "torsoupr_g",
            "head",
            "tongue",
            "eyela",
            "mpfb_hair",
        ] {
            assert_eq!(
                kind_of(&ir, &kinds, skipped),
                DebugBoneKind::Skip,
                "{skipped} should be skipped"
            );
        }

        assert_eq!(
            kind_of(&ir, &kinds, "necklwr_g"),
            DebugBoneKind::Bone {
                draw_parent_line: false
            }
        );
        for bone in ["neck_g", "hturn_g", "head_g", "talkdummy", "f_jaw_g"] {
            assert_eq!(
                kind_of(&ir, &kinds, bone),
                DebugBoneKind::Bone {
                    draw_parent_line: true
                },
                "{bone} should be drawn with parent line"
            );
        }
        assert_eq!(
            kind_of(&ir, &kinds, "gogglehook"),
            DebugBoneKind::Hook {
                draw_parent_line: true
            }
        );
        assert_eq!(
            kind_of(&ir, &kinds, "maskhook"),
            DebugBoneKind::Hook {
                draw_parent_line: true
            }
        );
    }

    pub fn bones_rigid_droid_uses_animated_and_mesh_hierarchy_without_origin_rays() {
        let nodes = vec![
            node("p_t3m4", None, true),            // 0
            node("cutscenedummy", Some(0), true),  // 1
            node("rootdummy", Some(1), true),      // 2
            node("chassis", Some(2), true),        // 3
            node("head", Some(3), true),           // 4
            node("camerahook", Some(0), true),     // 5
            node("impact_bolt", Some(0), true),    // 6
            node("lightsaberhook", Some(0), true), // 7
            node("droid_light", Some(0), true),    // 8
        ];
        let meshes = vec![mesh(3, None), mesh(4, None)];
        let lights = vec![LightIr {
            node: 8,
            color: [1.0; 3],
            radius: 2.0,
            multiplier: 1.0,
            ambient_only: false,
            dynamic_type: 1,
            shadow: false,
        }];
        let ir = model(nodes, meshes, lights);
        let kinds = classify_debug_bones(&ir);

        for skipped in [
            "p_t3m4",
            "cutscenedummy",
            "camerahook",
            "impact_bolt",
            "lightsaberhook",
            "droid_light",
        ] {
            assert_eq!(
                kind_of(&ir, &kinds, skipped),
                DebugBoneKind::Skip,
                "{skipped} should be skipped"
            );
        }

        assert_eq!(
            kind_of(&ir, &kinds, "rootdummy"),
            DebugBoneKind::Bone {
                draw_parent_line: false
            }
        );
        assert_eq!(
            kind_of(&ir, &kinds, "chassis"),
            DebugBoneKind::Bone {
                draw_parent_line: true
            }
        );
        assert_eq!(
            kind_of(&ir, &kinds, "head"),
            DebugBoneKind::Bone {
                draw_parent_line: true
            }
        );
    }

    pub fn bones_disconnected_subtrees_skip_root_container() {
        let nodes = vec![
            node("root_container", None, true), // 0
            node("limb_a", Some(0), true),      // 1
            node("limb_b", Some(0), true),      // 2
            node("skin_mesh", Some(0), true),   // 3
        ];
        let meshes = vec![mesh(3, Some(vec![1, 2]))];
        let ir = model(nodes, meshes, Vec::new());
        let kinds = classify_debug_bones(&ir);

        assert_eq!(kind_of(&ir, &kinds, "root_container"), DebugBoneKind::Skip);
        assert_eq!(
            kind_of(&ir, &kinds, "limb_a"),
            DebugBoneKind::Bone {
                draw_parent_line: false
            }
        );
        assert_eq!(
            kind_of(&ir, &kinds, "limb_b"),
            DebugBoneKind::Bone {
                draw_parent_line: false
            }
        );
        assert_eq!(kind_of(&ir, &kinds, "skin_mesh"), DebugBoneKind::Skip);
    }
}
