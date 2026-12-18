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

use std::collections::{BTreeMap, BTreeSet};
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

use crate::state::EditorState;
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

/// Active diagnostic visualization mode (Phase 4).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum DebugMode {
    #[default]
    Off,
    Wireframe,
    Bones,
    Dangly,
    Capsules,
    Channel(String),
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
    pub(crate) active_clip: Option<String>,
    pub(crate) clip_playing: bool,
    pub(crate) clip_speed: f32,
    pub(crate) clip_time: f32,
    /// Optional manual eyelid tuning override `(gain, max_turn_deg)` for Phase 3.
    pub(crate) eyelid_override: Option<(f32, f32)>,
    /// Active `.lip`/`.wav` speech preview.
    pub(crate) speech: Option<SpeechPreview>,
    /// Physics sandbox settings.
    pub(crate) physics_enabled: bool,
    pub(crate) wind_x: f32,
    pub(crate) impulse: Option<PhysicsImpulse>,
    /// Phase 4 diagnostic overlay & channel view.
    pub(crate) debug: DebugMode,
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
        Self {
            game,
            spec,
            stage,
            at,
            yaw_deg,
            light_yaw_deg: 0.0,
            stage_model_count: 0,
            char_entities: Vec::new(),
            char_blades: Vec::new(),
            body_model_idx: None,
            head_model_idx: None,
            head_rigid: HeadRigid::default(),
            available_clips: Vec::new(),
            active_clip: None,
            clip_playing: true,
            clip_speed: 1.0,
            clip_time: 0.0,
            eyelid_override: None,
            speech: None,
            physics_enabled: true,
            wind_x: 0.0,
            impulse: None,
            debug: DebugMode::Off,
            channel_backup: BTreeMap::new(),
            compare_vanilla: false,
            stats: CharacterStats::default(),
            lod_override: "auto".into(),
            triptych: None,
            last_triptych: None,
            pending_reload: None,
            initial_entities_bound: false,
            orbit_target: [at[0], at[1], at[2] + 1.05],
            orbit_distance: 2.4,
            orbit_yaw_deg: yaw_deg + 180.0,
            orbit_pitch_deg: -6.0,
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
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.pending_reload.is_some() || self.triptych.is_some()
    }
}

/// Builds a calibrated mid-grey 1 m studio floor + rotatable 3-point PBR light
/// rig as static `Placed` models + procedural floor texture.
fn neutral_stage_models(light_yaw_deg: f32) -> (Vec<Placed>, BTreeMap<String, TextureIr>) {
    // 10 m x 10 m floor at z = 0 with calibrated 18% reflectance mid-grey grid.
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
            ambient: [0.18, 0.18, 0.20],
            diffuse: [0.62, 0.62, 0.64],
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
    };

    // Calibrated 128x128 mid-grey 1 m tile grid texture.
    let side = 128usize;
    let mut rgba = vec![0u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let line = x == 0 || y == 0 || x == side - 1 || y == side - 1;
            let sub = x == side / 2 || y == side / 2;
            let v = if line {
                92
            } else if sub {
                108
            } else {
                122
            };
            let idx = (y * side + x) * 4;
            rgba[idx] = v;
            rgba[idx + 1] = v;
            rgba[idx + 2] = v + 3;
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

    // Clean 3-point PBR light rig aligned to character facing (+X at yaw=0) and
    // rotating around Z by `light_yaw_deg`.
    let yaw = light_yaw_deg.to_radians();
    let rot_xy = |x: f32, y: f32, z: f32| -> [f32; 3] {
        let (s, c) = yaw.sin_cos();
        [x * c - y * s, x * s + y * c, z]
    };
    let light_specs = [
        // Key light: front-right-high (35° off character front +X), warm daylight
        (
            "key_light",
            rot_xy(3.1, -1.7, 2.5),
            [1.0, 0.97, 0.93],
            18.0,
            1.55,
        ),
        // Fill light: front-left-mid, cool soft fill eliminating crushed shadows
        (
            "fill_light",
            rot_xy(2.4, 2.6, 1.8),
            [0.84, 0.90, 1.0],
            18.0,
            0.95,
        ),
        // Rim light: back-left-high, crisp hair/shoulder separation
        (
            "rim_light",
            rot_xy(-2.6, 1.6, 2.4),
            [0.95, 0.98, 1.0],
            16.0,
            1.15,
        ),
        // Soft front-low bounce so under-chin / eye sockets / floor read cleanly
        (
            "bounce_light",
            rot_xy(2.6, 0.0, 0.75),
            [0.94, 0.92, 0.90],
            14.0,
            0.45,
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
    for (i, (name, pos, color, radius, multiplier)) in light_specs.into_iter().enumerate() {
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
            shadow: i == 0,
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
        if name == "kjk_studio_neutral_floor" {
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
    let mut scene = if char_state.stage.eq_ignore_ascii_case("neutral") {
        let (stage_models, stage_textures) = neutral_stage_models(char_state.light_yaw_deg);
        LoadedScene {
            loose: None,
            name: "character_neutral".into(),
            game: Some(char_state.game),
            models: stage_models,
            textures: stage_textures,
            images: Default::default(),
            missing: Vec::new(),
            missing_body_textures: Vec::new(),
            default_envmap: Some("cm_baremetal".into()),
            camera_styles: Default::default(),
            probes: Arc::new(kjk_game::light_probes::AreaProbes::default()),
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
            ambient: [0.38, 0.38, 0.40],
            fog: Some(kjk_game::lights::Fog {
                color: [0.16, 0.17, 0.19],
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
            char_state.orbit_target = [entry_pos[0], entry_pos[1], entry_pos[2] + 1.05];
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

    // Populate supermodel clip catalog for the animation browser (Phase 3).
    char_state.available_clips = kjk_game::viewer::list_clips_in_chain(
        &mut loader.models,
        resolver,
        &scene.models[body_idx].ir,
    );
    char_state.active_clip = scene.models[body_idx].clip.as_ref().map(|c| c.name.clone());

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

    let (char_textures, missing) =
        kjk_game::viewer::textures(resolver, &scene.models[char_state.stage_model_count..]);
    scene.textures.extend(char_textures);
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
/// metres, degrees).
pub(crate) fn camera_preset_pose(
    preset: &str,
    at: [f32; 3],
    yaw_deg: f32,
) -> Option<(console::CameraPose, [f32; 3], f32, f32, f32)> {
    // Character faces `yaw_deg` (where 0 = +X, 90 = +Y; in KOTOR facing 0 faces +Y
    // after `-90°` turn in `place_look`, so `front_angle = yaw_deg`).
    let (dist, rel_yaw, z_target, pitch) = match preset.to_ascii_lowercase().as_str() {
        "front" | "full" => (2.35, 0.0, 1.00, -5.0),
        "back" => (2.35, 180.0, 1.00, -5.0),
        "flank" | "right" => (2.10, -75.0, 1.00, -5.0),
        "left" => (2.10, 75.0, 1.00, -5.0),
        "face" | "head" => (0.62, 12.0, 1.56, -2.0),
        "eyes" => (0.36, 0.0, 1.60, 0.0),
        "mouth" => (0.34, 8.0, 1.52, 2.0),
        "nape" => (0.65, 165.0, 1.52, -4.0),
        "hips" | "flaps" => (1.35, -35.0, 0.85, -8.0),
        _ => return None,
    };
    let orbit_yaw = yaw_deg + rel_yaw;
    let target = [at[0], at[1], at[2] + z_target];
    let pose = orbit_to_camera_pose(target, dist, orbit_yaw, pitch);
    Some((pose, target, dist, orbit_yaw, pitch))
}

/// Converts `(target, distance, orbit_yaw_deg, pitch_deg)` into a `CameraPose`
/// looking at `target`.
pub(crate) fn orbit_to_camera_pose(
    target: [f32; 3],
    distance: f32,
    orbit_yaw_deg: f32,
    pitch_deg: f32,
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
        fov: None,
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

    // Incrementally load ONLY missing or dirty textures (zero copy for unchanged 4K maps!).
    let (updated_keys, _missing) = kjk_game::viewer::textures_incremental(
        resolver,
        &new_models,
        &mut scene.textures,
        dirty_stems,
    );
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
    if char_state.available_clips.is_empty()
        || !char_state
            .stats
            .body_model
            .eq_ignore_ascii_case(&new_models[body_local].ir.name)
    {
        char_state.available_clips = kjk_game::viewer::list_clips_in_chain(
            &mut loader.models,
            resolver,
            &new_models[body_local].ir,
        );
    }
    char_state.active_clip = new_models[body_local].clip.as_ref().map(|c| c.name.clone());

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
        PendingAction::FullStage => {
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
                if key == "kjk_studio_neutral_floor" {
                    continue;
                }
                let lower = key.to_ascii_lowercase();
                if let Some((base, suffix)) = lower.split_once(".kjk_") {
                    dirty_stems.insert(format!("{base}_{suffix}"));
                    stale_keys.push(key.clone());
                } else {
                    dirty_stems.insert(lower.clone());
                    for sfx in ["_n", "_rm", "_e", "_h"] {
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
                        for sfx in ["_n", "_rm", "_e", "_h"] {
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

            // Tier 0: ONLY `models/*.toml` changed -> update eyelid/speech config live (< 2 ms)!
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
                            for suffix in ["_n", "_rm", "_h", "_g"] {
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
        cs.spec.clip = Some("rest".into());
        return Ok("ok: clip set to rest pose".into());
    }
    let mut cache = BTreeMap::new();
    let chosen = kjk_game::viewer::clip(&mut cache, resolver, cs.game, &body_placed.ir, clip_name)?
        .ok_or_else(|| format!("clip '{clip_name}' not found in supermodel chain"))?;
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
            if sm.index == head_idx
                && let Some(anim) = kjk_game::scene::animator(&head_placed, &head_clip, &sm.nodes)
            {
                commands.entity(entity).insert(anim);
            }
        }
    }
    cs.active_clip = Some(clip_name.to_string());
    cs.spec.clip = Some(clip_name.to_string());
    Ok(format!("ok: clip {clip_name} ({length:.2} s)"))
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
    let mut cache = BTreeMap::new();
    let talk_clip = kjk_game::viewer::clip(&mut cache, resolver, cs.game, &placed.ir, "talk")?
        .ok_or_else(|| format!("no `talk` clip found on {}", placed.ir.name))?;
    let talk_animator = kjk_game::scene::animator(placed, &talk_clip, nodes);
    let rig = kjk_game::speech::Rig::bind(&placed.ir, nodes, &talk_clip);
    let coarticulation =
        kjk_game::model_file::load(resolver, &placed.ir.name).is_some_and(|cfg| cfg.speech);
    let duration = lip.length;
    cs.speech = Some(SpeechPreview {
        vo_resref: vo_resref.to_string(),
        lip,
        envelope,
        time: at_seconds.unwrap_or(0.0),
        playing: at_seconds.is_none(),
        coarticulation,
        talk_animator,
        rig,
    });
    Ok(format!(
        "ok: speaking {vo_resref} ({duration:.2} s, coarticulation={})",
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

    // Sync clip playback speed / pause into `AnimationTime`.
    // Always clear `anim_time.0` back to `None` when playing at 1.0x so
    // unpausing or returning from a non-1.0 speed never leaves the clock stuck!
    if !cs.clip_playing {
        anim_time.0 = Some(cs.clip_time);
    } else if (cs.clip_speed - 1.0).abs() > 1e-4 {
        cs.clip_time += dt * cs.clip_speed;
        anim_time.0 = Some(cs.clip_time);
    } else {
        cs.clip_time = time.elapsed_secs();
        anim_time.0 = None;
    }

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

/// Updates the default gizmo depth bias so `Bones` and `Dangly` overlays draw
/// x-ray on top of geometry while `Wireframe` respects depth. Kept separate
/// from `draw_character_debug` because `Gizmos` internally reads
/// `Res<GizmoConfigStore>`.
pub(crate) fn sync_debug_gizmo_config(
    cs: Res<CharacterState>,
    mut gizmo_config: ResMut<GizmoConfigStore>,
) {
    let (config, _) = gizmo_config.config_mut::<DefaultGizmoConfigGroup>();
    let want_xray = matches!(cs.debug, DebugMode::Bones | DebugMode::Dangly);
    let target_bias = if want_xray { -1.0 } else { 0.0 };
    if (config.depth_bias - target_bias).abs() > 1e-4 {
        config.depth_bias = target_bias;
    }
}

/// System: draws Phase 4 diagnostic overlays (live skinned wireframe, x-ray
/// bones/hooks, dangly constraint heatmap) directly with Bevy `Gizmos`.
pub(crate) fn draw_character_debug(
    cs: Res<CharacterState>,
    scene: Option<Res<SceneContent>>,
    scene_models: Query<&SceneModel>,
    globals: Query<&GlobalTransform>,
    mut gizmos: Gizmos,
) {
    if matches!(cs.debug, DebugMode::Off | DebugMode::Channel(_)) {
        return;
    }
    let Some(scene) = scene else { return };
    for sm in &scene_models {
        if sm.index < cs.stage_model_count {
            continue;
        }
        let Some(placed) = scene.0.models.get(sm.index) else {
            continue;
        };
        match cs.debug {
            DebugMode::Bones => {
                for (node_idx, node) in placed.ir.nodes.iter().enumerate() {
                    let Some(&ent) = sm.nodes.get(node_idx) else {
                        continue;
                    };
                    let Ok(gt) = globals.get(ent) else { continue };
                    let pos = gt.translation();
                    let is_hook = node.name.to_ascii_lowercase().contains("hook")
                        || node.name.eq_ignore_ascii_case("rhand")
                        || node.name.eq_ignore_ascii_case("lhand");
                    let color = if is_hook {
                        Color::srgb(0.1, 1.0, 0.3)
                    } else {
                        Color::srgb(1.0, 0.85, 0.2)
                    };
                    if let Some(parent_idx) = node.parent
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
                // Highlight main body skeleton & ground circle for collision clearance check.
                let base = game_to_bevy() * Vec3::from_array(cs.at);
                gizmos.circle(
                    Isometry3d::new(
                        base + Vec3::Y * 0.02,
                        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    ),
                    0.35,
                    Color::srgb(0.2, 1.0, 0.4),
                );
            }
            DebugMode::Off | DebugMode::Channel(_) => {}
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
    let rgba = match rm.encoding {
        Encoding::Rgba8 => top.clone(),
        Encoding::Bc1 | Encoding::Bc1Holes => fmt_odyssey::dxt::decode(top, w, h, false)?,
        Encoding::Bc3 => fmt_odyssey::dxt::decode(top, w, h, true)?,
        Encoding::Rgba16Float => return None,
    };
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
        cs.orbit_distance = (cs.orbit_distance * (1.0 - scroll * 0.10)).clamp(0.25, 12.0);
        changed = true;
    }
    if changed {
        camera_request.0 = Some(orbit_to_camera_pose(
            cs.orbit_target,
            cs.orbit_distance,
            cs.orbit_yaw_deg,
            cs.orbit_pitch_deg,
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
                camera_preset_pose(name, cs.at, cs.yaw_deg)
            {
                cs.orbit_target = target;
                cs.orbit_distance = dist;
                cs.orbit_yaw_deg = yaw;
                cs.orbit_pitch_deg = pitch;
                camera_request.0 = Some(pose);
                Some(format!("ok: camera preset {name}"))
            } else {
                Some(
                    "camera preset takes front, back, flank, left, right, face, eyes, mouth, nape, hips, or full"
                        .into(),
                )
            }
        }
        ["light_yaw", deg] => match deg.parse::<f32>() {
            Ok(d) if d.is_finite() => {
                cs.light_yaw_deg = d.rem_euclid(360.0);
                cs.pending_reload = Some(PendingAction::FullStage);
                Some(format!("ok: light_yaw {:.1}", cs.light_yaw_deg))
            }
            _ => Some("light_yaw takes degrees".into()),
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
            cs.pending_reload = Some(PendingAction::FullStage);
            Some(format!("ok: stage {}", cs.stage))
        }
        ["character", "mannequin", preset] => match MannequinPreset::parse(preset) {
            Some(p) => {
                p.apply_to(&mut cs.spec);
                cs.pending_reload = Some(PendingAction::CharacterOnly);
                Some(format!("ok: mannequin {}", p.label()))
            }
            None => Some("mannequin takes female or male".into()),
        },
        ["character", "appearance", row] => match row.parse::<u32>() {
            Ok(n) => {
                cs.spec.appearance = Some(n);
                cs.spec.body = None;
                cs.spec.body_tex = None;
                cs.pending_reload = Some(PendingAction::CharacterOnly);
                Some(format!("ok: appearance {n}"))
            }
            Err(_) => Some("appearance takes a numeric appearance.2da row".into()),
        },
        ["character", "body", val] => {
            cs.spec.body = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: body {val}"))
        }
        ["character", "body_tex", val] => {
            cs.spec.body_tex = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: body_tex {val}"))
        }
        ["character", "head", val] => {
            cs.spec.head = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: head {val}"))
        }
        ["character", "head_tex", val] => {
            cs.spec.head_tex = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: head_tex {val}"))
        }
        ["character", "armor", val] => {
            cs.spec.armor = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: armor {val}"))
        }
        ["character", "headgear", val] => {
            cs.spec.headgear = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: headgear {val}"))
        }
        ["character", "rhand", val] => {
            cs.spec.rhand = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: rhand {val}"))
        }
        ["character", "lhand", val] => {
            cs.spec.lhand = (!val.eq_ignore_ascii_case("none")).then(|| (*val).to_string());
            cs.pending_reload = Some(PendingAction::CharacterOnly);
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
            cs.pending_reload = Some(PendingAction::CharacterOnly);
            Some(format!("ok: hook {node} = {mdl}"))
        }
        ["character", "compare", toggle] => {
            cs.compare_vanilla =
                matches!(toggle.to_ascii_lowercase().as_str(), "on" | "1" | "true");
            cs.pending_reload = Some(PendingAction::CharacterOnly);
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
            cs.pending_reload = Some(PendingAction::CharacterLod);
            Some(format!("ok: lod {label}"))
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
        ["clip", name, rest @ ..] => {
            if let Some(t) = rest.first().and_then(|s| s.parse::<f32>().ok()) {
                cs.clip_time = t;
                cs.clip_playing = false;
            } else {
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
            cs.pending_reload = Some(PendingAction::CharacterOnly);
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
            cs.debug = DebugMode::Wireframe;
            Some("ok: debug wireframe".into())
        }
        ["debug", "bones"] => {
            cs.debug = DebugMode::Bones;
            Some("ok: debug bones".into())
        }
        ["debug", "dangly"] => {
            cs.debug = DebugMode::Dangly;
            Some("ok: debug dangly".into())
        }
        ["debug", "capsules"] => {
            cs.debug = DebugMode::Capsules;
            Some("ok: debug capsules".into())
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
            cs.pending_reload = Some(PendingAction::CharacterOnly);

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
    if state.pending_char_commands.is_empty() {
        return;
    }
    let queued = std::mem::take(&mut state.pending_char_commands);
    for owned in queued {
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

    egui::Panel::right("character_preview_panel")
        .default_size(300.0)
        .show(root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Character Studio");
                ui.horizontal(|ui| {
                    if ui.button("Reload (F5)").clicked() {
                        state.manual_reload_requested = true;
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
                    for (arg, title) in [
                        ("high", "High"),
                        ("med", "Med"),
                        ("low", "Low"),
                        ("auto", "Auto"),
                    ] {
                        if ui.small_button(title).clicked() {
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
                ui.collapsing("Camera & Stage", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for preset in [
                            "front", "back", "flank", "face", "eyes", "mouth", "nape", "hips",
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
                    let mut yaw = cs.light_yaw_deg;
                    if ui
                        .add(egui::Slider::new(&mut yaw, 0.0..=360.0).text("Light yaw"))
                        .drag_stopped()
                    {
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
                ui.collapsing("Animation & Speech", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for pose in ["rest", "pause1", "walk", "run", "tlknorm", "victory1"] {
                            if ui.small_button(pose).clicked() {
                                state.pending_commands.push(format!("clip {pose}"));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .small_button(if cs.clip_playing { "Pause" } else { "Play" })
                            .clicked()
                        {
                            cs.clip_playing = !cs.clip_playing;
                        }
                        ui.add(egui::Slider::new(&mut cs.clip_speed, 0.0..=2.5).text("Speed"));
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut cs.clip_filter)
                            .hint_text("Filter supermodel clips..."),
                    );
                    let filter = cs.clip_filter.to_ascii_lowercase();
                    egui::ScrollArea::vertical()
                        .id_salt("clip_browser_scroll")
                        .max_height(120.0)
                        .show(ui, |ui| {
                            for (name, len) in &cs.available_clips {
                                if !filter.is_empty()
                                    && !name.to_ascii_lowercase().contains(&filter)
                                {
                                    continue;
                                }
                                let active = cs.active_clip.as_deref() == Some(name.as_str());
                                if ui
                                    .selectable_label(active, format!("{name} ({len:.2}s)"))
                                    .clicked()
                                {
                                    state.pending_commands.push(format!("clip {name}"));
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut cs.talk_input)
                                .hint_text("VO resref (.lip/.wav)")
                                .desired_width(140.0),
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
            camera_request.0 = Some(orbit_to_camera_pose(
                cs.orbit_target,
                cs.orbit_distance,
                cs.orbit_yaw_deg,
                cs.orbit_pitch_deg,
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
    camera_request.0 = Some(orbit_to_camera_pose(
        cs.orbit_target,
        cs.orbit_distance,
        cs.orbit_yaw_deg,
        cs.orbit_pitch_deg,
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
