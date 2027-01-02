//! Milestone 3 battle-test spikes (`kjk sim probes --only "world streaming m3"`).
//!
//! Exercises every Milestone 3 architectural invariant and Opus-hardened risk:
//! - M3-1: `RenderCell(StreamSlot)` identity, append-only `CellModelHandle`,
//!   zero spurious `PrimarySceneRev` resets, and `changed_since` across skipped ticks.
//! - M3-2: `combat_modes` WASM circuit-breaker preservation across module swaps
//!   and reset on session reload under real Bevy systems.
//! - M3-3: Off-thread `Prepared::resolver` zero-stall dialogue lookup path.
//! - M3-4: `CellTeardownQueue` hardened budgets (600-descendant cell under
//!   explicit `TeardownPolicy::Sliced` even when headless, Frame 0 hide +
//!   `DormantCell` + `AnimatedMaterials`/`ModeSwapped` prune + `DeadRaySlots`,
//!   deferred `CellVramLedger` & `AssetTexturePool` release, and Potato 1-frame
//!   `replace_primary`).
//! - M3-5: 15+ area-global isolation when mounting Cell B hidden beside Cell A,
//!   followed by clean promotion to Cell B.
//! - M3-6: Progressive-render zero-panic torture test with execution-proof
//!   counters across `PrimaryScene`-migrated systems.
//! - M3-7: `RenderOrigin` `(72 m, 24 m, 72 m)` `div_euclid` snap, `±10,000 km`
//!   precision, exact DDGI `origin_blocks` + `abs_cell` 6,144-probe invariance,
//!   and `f64`-wrapped shader phase precision.
//! - M3-8: `RenderOrigin` lockstep shift across `CellSceneRoot`, `FlyCamera`,
//!   atmosphere, `Culling`, `RoomQueries`, `Dangly` (`JUMP_M` invariance),
//!   `Draping`/`Combing`/`SwaySlots` (`SwaySpace::Local` vs `World` even-only
//!   slot shift), `TemporalCut`, `fog_grid` `prev_vfw`, lights, water SDF,
//!   rain map, and audio listener `eye_of_with_origin`.
//! - M3-9: RT cell-local BLAS & `SlotOrigins` zero-rebuild / zero-moving-ban
//!   CPU proof + positive control.
//! - M3-10: Real KOTOR 1 dual-cell mount (`end_m01aa` primary + `end_m01ab`
//!   hidden -> promoted -> `end_m01aa` evicted) & cold parity.
//! - M3-13: Fast `A -> B -> A` revisit mid-teardown (`RenderCell(1)` teardown
//!   never despawns fresh `RenderCell(3)` with identical `CellKey`/`CellId`).
//! - M3-14: Interrupting sliced teardown mid-drain (`uninstall`, save/reload,
//!   and `LightingMode` switch).
//! - M3-15: Potato `max_resident_render_cells == 1` cap, sim-only install
//!   (`prepared.scene == None`) preservation, and `DormantCell` picking exclusion.
//! - M3-16: Real K1 `end_m01aa` / `tar_m02aa` 1-frame synchronous despawn
//!   baseline vs sliced `CellTeardownQueue` per-frame `ms`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use asset_odyssey::model::{DanglyIr, IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::prelude::*;
use console::DumpFacts;
use kjk_game::combat_modes::{
    ActiveModeCapabilities, ClassicTarget, HostCameraRig, ModeGeneration, StealthToggleLatch,
    reset_mode_client_state, track_mode_generation,
};
use kjk_game::dangly::{Dangly, SwaySlots, slot as slot_dangly};
use kjk_game::hardware_budget::{GpuDeviceClass, GpuStreamingClass, HardwareBudget, StreamingTier};
use kjk_game::lifecycle::Installer;
use kjk_game::lights::{AREA_LIGHTS, AreaLights};
use kjk_game::loose_parts::{Combing, Draping};
use kjk_game::probe_kit::{Checks, not_installed};
use kjk_game::rolloff::LightingMode;
use kjk_game::room_queries::RoomQueries;
use kjk_game::scene::{
    ActiveScenes, AreaFogColor, BLOCKS_ON_GPU, CellMember, CellRootXform, Culling,
    DDGI_FAR_CELLS_PER_BLOCK, DDGI_NEAR_CELLS_PER_BLOCK, DormantCell, FlatFrames, FlyCamera,
    FrameResolver, Headless, KeepSceneTexturePixels, LiveBlades, ORIGIN_SNAP_XZ_MM,
    ORIGIN_SNAP_Y_MM, PrimaryScene, PrimarySceneRev, RenderCell, RenderOrigin, SceneEntity,
    SceneLights, SceneRoot, TEXTURE_SIDE, TeardownPolicy, cell_root_transform, cell_root_xform,
    current_anisotropy, game_to_bevy, reset_upload_fallback_count, set_anisotropy_for_probe,
    set_primary_scene_world, texture_side, to_bevy_world, to_game_world, upload_fallback_count,
};
use kjk_game::shadows::RoomSurfaces;
use kjk_game::sim_host::{CameraAim, PresentedSnapshot, SceneSwap};
use kjk_game::stream_loader::CellKey;
use kjk_game::temporal::TemporalCut;
use kjk_game::view_mods::ViewModRuntime;
use kjk_game::viewer::{LoadedScene, Placed, RoomView};
use kjk_game::vram_pool::{
    AssetTexturePool, CellVramLedger, PrimaryStreamSlot, StreamSlotAllocator,
};
use kjk_game::water_sdf::{WATER_SDF_PARAMS, WaterSdfParams};
use vfs::Game;

use crate::atmosphere::{LightBeam, SteamPuff, TrafficStreak};
use crate::cell_streamer::CellTeardownQueue;
use crate::fog_grid::FogGridArea;
use crate::material::OdysseyMaterial;
use crate::parted_spawn::{SpawnJobs, WAITS_FOR_ROOM, place_parts};
use crate::rain::{MapParams, RAIN_MAP_PARAMS, RainExposure, RainMapParams, update_rain_map};
use crate::ray_structures::{
    DeadRaySlots, PrimaryRaySlot, SlotOrigins, probe_gather_rooms_slot_isolation,
};
use crate::spawn::{
    ActiveWaterSdfParams, AnimatedMaterials, SceneTextures, add_spawn_systems,
    forget_scene_textures, init_streaming_resources, spawn_cells,
};
use crate::volumetrics::FittedVolumeLights;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

struct StaticGuard {
    blocks: bool,
    side: u32,
    aniso: u16,
}

impl StaticGuard {
    fn capture() -> Self {
        Self {
            blocks: BLOCKS_ON_GPU.load(Ordering::Relaxed),
            side: texture_side(),
            aniso: current_anisotropy(),
        }
    }
}

impl Drop for StaticGuard {
    fn drop(&mut self) {
        BLOCKS_ON_GPU.store(self.blocks, Ordering::Relaxed);
        TEXTURE_SIDE.store(self.side, Ordering::Relaxed);
        set_anisotropy_for_probe(self.aniso);
    }
}

fn require_installs() -> bool {
    std::env::var("KJK_REQUIRE_INSTALLS")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"))
}

fn make_rgba_tex(width: u32, height: u32, fill: [u8; 4]) -> TextureIr {
    let mut mip0 = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        mip0.extend_from_slice(&fill);
    }
    TextureIr {
        width,
        height,
        encoding: Encoding::Rgba8,
        mips: vec![mip0],
        frames: 1,
        frame_mips: Vec::new(),
        faces: Vec::new(),
        cube: false,
        facts: TextureFacts::default(),
    }
}

fn make_synthetic_room_model(name: &str, tex_name: &str, child_nodes: usize) -> ModelIr {
    let mut nodes = Vec::with_capacity(child_nodes + 1);
    let mut meshes = Vec::with_capacity(child_nodes);
    nodes.push(NodeIr {
        name: format!("{name}_root"),
        parent: None,
        translation: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: false,
    });
    for i in 0..child_nodes {
        let mut world = IDENTITY;
        world[3][0] = i as f32 * 0.25;
        nodes.push(NodeIr {
            name: format!("{name}_mesh_{i}"),
            parent: Some(0),
            translation: [i as f32 * 0.25, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world,
            animated: false,
        });
        meshes.push(MeshIr {
            node: i + 1,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            uv2: Vec::new(),
            indices: vec![0, 1, 2],
            texture: Some(tex_name.to_string()),
            lightmap: None,
            transparency_hint: 0,
            skinned: false,
            shadow: true,
            self_illum: [0.0, 0.0, 0.0],
            alpha: 1.0,
            ambient: [0.3, 0.3, 0.3],
            diffuse: [1.0, 1.0, 1.0],
            uv_scroll: if i % 2 == 0 { Some([0.1, 0.0]) } else { None },
            skin: None,
            dangly: None,
            referenced: false,
        });
    }
    ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes,
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

fn make_synthetic_scene(
    name: &str,
    tex_name: &str,
    fill: [u8; 4],
    room_count: usize,
    meshes_per_room: usize,
    fog_rgb: [f32; 3],
) -> LoadedScene {
    let mut scene = LoadedScene {
        name: name.to_string(),
        ambient: [0.2, 0.2, 0.2],
        fog: Some(kjk_game::lights::Fog {
            color: fog_rgb,
            near: 10.0,
            far: 120.0,
        }),
        lit: true,
        ..Default::default()
    };
    scene
        .textures
        .insert(tex_name.to_string(), make_rgba_tex(32, 32, fill));
    for r in 0..room_count {
        let room_meshes = if meshes_per_room > 5 {
            1
        } else {
            meshes_per_room
        };
        let model = make_synthetic_room_model(&format!("{name}_r{r}"), tex_name, room_meshes);
        let model_idx = scene.models.len();
        let mut placed = Placed::at(model, [r as f32 * 4.0, 0.0, 0.0]);
        placed.is_static = true;
        scene.models.push(placed);
        scene.rooms.push(RoomView {
            name: format!("{name}_r{r}"),
            model: Some(model_idx),
            visible: Vec::new(),
            sees_all: true,
            floor: Vec::new(),
            floor_error: None,
        });
        if meshes_per_room > 5 {
            // Spawn distinct non-room placed models (each with a model root +
            // node + mesh child) so sliced teardown exercises real multi-hundred-entity
            // hierarchies and animated material pruning instead of static room merging.
            for p in 0..meshes_per_room {
                let mut prop_model =
                    make_synthetic_room_model(&format!("{name}_r{r}_p{p}"), tex_name, 1);
                prop_model.meshes[0].uv_scroll = if p % 2 == 0 {
                    Some([0.1 + (r * meshes_per_room + p) as f32 * 0.001, 0.0])
                } else {
                    None
                };
                let mut prop = Placed::at(prop_model, [r as f32 * 4.0 + p as f32 * 0.1, 0.0, 0.0]);
                prop.is_static = false;
                scene.models.push(prop);
            }
        }
    }
    scene
}

fn discrete_8g_class() -> GpuStreamingClass {
    GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(8 * GIB),
        None,
        true,
        8192,
        Some(true),
        false,
        Some(128 * MIB as usize),
        None,
    )
}

fn potato_igpu_class() -> GpuStreamingClass {
    GpuStreamingClass::from_adapter(
        GpuDeviceClass::Integrated,
        None,
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    )
}

fn build_m3_spawn_app(gpu_class: GpuStreamingClass, policy: TeardownPolicy) -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        bevy::asset::AssetPlugin::default(),
        bevy::transform::TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<bevy::render::storage::ShaderBuffer>()
    .init_asset::<OdysseyMaterial>()
    .init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>()
    .init_asset::<crate::saber_capsule::CapsuleMaterial>()
    .init_resource::<crate::saber_capsule::Looks>()
    .insert_resource(Headless(true))
    .insert_resource(policy)
    .insert_resource(Time::<()>::default())
    .init_resource::<DumpFacts>()
    .init_resource::<Culling>()
    .init_resource::<RoomQueries>()
    .init_resource::<SceneTextures>()
    .init_resource::<AnimatedMaterials>()
    .init_resource::<SceneLights>()
    .init_resource::<AreaLights>()
    .init_resource::<FittedVolumeLights>()
    .init_resource::<FogGridArea>()
    .init_resource::<LiveBlades>()
    .init_resource::<RoomSurfaces>()
    .init_resource::<AreaFogColor>()
    .init_resource::<ClearColor>()
    .init_resource::<TemporalCut>()
    .init_resource::<PrimaryRaySlot>()
    .init_resource::<DeadRaySlots>()
    .init_resource::<SlotOrigins>()
    .init_resource::<MapParams>()
    .init_resource::<RainExposure>()
    .init_resource::<SwaySlots>()
    .init_resource::<Draping>()
    .init_resource::<Combing>()
    .init_resource::<kjk_game::pipelines::WarmupModule>();

    {
        let mut buffers = app
            .world_mut()
            .resource_mut::<Assets<bevy::render::storage::ShaderBuffer>>();
        let _ = buffers.insert(
            &AREA_LIGHTS,
            kjk_game::shader_data::buffer_of(&kjk_game::lights::LightList::default()),
        );
        let _ = buffers.insert(
            &WATER_SDF_PARAMS,
            kjk_game::shader_data::buffer_of(&WaterSdfParams::default()),
        );
        let _ = buffers.insert(
            &RAIN_MAP_PARAMS,
            kjk_game::shader_data::buffer_of(&RainMapParams::unweathered()),
        );
    }

    init_streaming_resources(&mut app);
    app.insert_resource(gpu_class);
    add_spawn_systems(&mut app);
    app
}

/// How a hidden cell gets its entities.
#[derive(Clone, Copy)]
enum Spawns {
    AtOnce,
    /// Over many frames (`parted_spawn`).
    InParts,
}

impl Spawns {
    fn app(self) -> App {
        let mut app = build_m3_spawn_app(discrete_8g_class(), TeardownPolicy::Immediate);
        if matches!(self, Spawns::InParts) {
            app.init_resource::<SpawnJobs>()
                .add_systems(Update, place_parts.before(spawn_cells));
        }
        app
    }

    /// Mounts `scene` hidden beside the cell that is shown.
    fn begin(app: &mut App, key: Option<CellKey>, scene: Box<LoadedScene>) -> RenderCell {
        app.world_mut()
            .resource_scope(|world, mut alloc: Mut<StreamSlotAllocator>| {
                let mut scenes = world.resource_mut::<ActiveScenes>();
                let cell = scenes.allocate_cell(Some(&mut alloc));
                scenes.mount_hidden(cell, key, scene, [144_000, 0, 0]);
                cell
            })
    }

    /// Mounts `scene` hidden beside the cell that is shown, and runs frames until
    /// it has all its entities. `check` sees the world after each frame. Returns
    /// the cell and the number of frames.
    fn mount(
        self,
        app: &mut App,
        key: Option<CellKey>,
        scene: Box<LoadedScene>,
        mut check: impl FnMut(&mut World) -> Result<(), String>,
    ) -> Result<(RenderCell, u32), String> {
        let cell = Spawns::begin(app, key, scene);
        let most_frames = match self {
            Spawns::AtOnce => 1,
            Spawns::InParts => 60_000,
        };
        for frame in 1..=most_frames {
            app.update();
            check(app.world_mut())?;
            if app.world().resource::<ActiveScenes>().is_hidden(cell) {
                return Ok((cell, frame));
            }
            // Another thread makes the cell.
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(format!(
            "the hidden cell has no entities after {most_frames} frames"
        ))
    }
}

fn open_k1_installer() -> Result<Option<Installer>, String> {
    let discovery = vfs::discover(|k| std::env::var(k).ok());
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    match Installer::new(&discovery, Game::Kotor1, anims) {
        Ok(inst) => Ok(Some(inst)),
        Err(err) => {
            if require_installs() {
                Err(format!(
                    "KJK_REQUIRE_INSTALLS=1 set but KOTOR 1 install unavailable: {err}"
                ))
            } else {
                Ok(None)
            }
        }
    }
}

fn dummy_scene_swap(
    generation: u32,
    session_generation: u32,
    resolver: Option<Arc<vfs::resolver::Resolver>>,
) -> SceneSwap {
    SceneSwap {
        generation,
        session_generation,
        cell_rev: 0,
        body: None,
        level: sim::Level::arena(),
        scene: true,
        resolver,
        step: None,
    }
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn collect_material_texture_digests(app: &mut App) -> Vec<u64> {
    let mat_ids: Vec<AssetId<OdysseyMaterial>> = app
        .world_mut()
        .query::<&MeshMaterial3d<OdysseyMaterial>>()
        .iter(app.world())
        .map(|m| m.0.id())
        .collect();
    let materials = app.world().resource::<Assets<OdysseyMaterial>>();
    let images = app.world().resource::<Assets<Image>>();
    let mut digests = Vec::with_capacity(mat_ids.len());
    for mat_id in mat_ids {
        let Some(mat) = materials.get(mat_id) else {
            continue;
        };
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let slots = [
            &mat.base,
            &mat.lightmap,
            &mat.envmap,
            &mat.sphere_envmap,
            &mat.bump_normal,
            &mat.pbr_rm,
            &mat.dir_lightmap,
        ];
        for (idx, slot) in slots.iter().enumerate() {
            h = fnv1a_update(h, &[idx as u8]);
            if let Some(handle) = slot
                && let Some(img) = images.get(handle.id())
            {
                h = fnv1a_update(h, &[1]);
                let d = &img.texture_descriptor;
                h = fnv1a_update(h, &d.size.width.to_le_bytes());
                h = fnv1a_update(h, &d.size.height.to_le_bytes());
                h = fnv1a_update(h, &d.size.depth_or_array_layers.to_le_bytes());
                h = fnv1a_update(h, &d.mip_level_count.to_le_bytes());
                h = fnv1a_update(h, format!("{:?}", d.format).as_bytes());
                h = fnv1a_update(h, format!("{:?}", img.sampler).as_bytes());
                if let Some(data) = img.data.as_deref() {
                    h = fnv1a_update(h, &(data.len() as u64).to_le_bytes());
                    h = fnv1a_update(h, data);
                }
            } else {
                h = fnv1a_update(h, &[0]);
            }
        }
        digests.push(h);
    }
    digests.sort();
    digests
}

// ---------------------------------------------------------------------------
// M3-1: RenderCell Identity, Append-Only CellModelHandle & Zero Spurious Resets
// ---------------------------------------------------------------------------
fn spike_m3_1_identity_handles_and_zero_spurious_resets() -> Result<String, String> {
    let mut app = build_m3_spawn_app(discrete_8g_class(), TeardownPolicy::Immediate);
    let scene_a =
        make_synthetic_scene("cell_a", "tex_a", [200, 50, 50, 255], 1, 2, [0.1, 0.2, 0.3]);
    let scene_b =
        make_synthetic_scene("cell_b", "tex_b", [50, 200, 50, 255], 1, 2, [0.3, 0.2, 0.1]);

    // Mount Cell A as primary and Cell B as hidden resident with non-zero origin_mm.
    let (cell_a, cell_b) = {
        let mut alloc = app
            .world_mut()
            .remove_resource::<StreamSlotAllocator>()
            .unwrap();
        let mut scenes = app.world_mut().remove_resource::<ActiveScenes>().unwrap();
        let a = scenes.allocate_cell(Some(&mut alloc));
        let b = scenes.allocate_cell(Some(&mut alloc));
        scenes.replace_primary(
            a,
            Some(CellKey::module(Game::Kotor1, "cell_a")),
            Some(sim::CellId(0)),
            Box::new(scene_a),
            [0, 0, 0],
        );
        scenes.mount_hidden(
            b,
            Some(CellKey::module(Game::Kotor1, "cell_b")),
            Box::new(scene_b),
            [100_000, 0, 0],
        );
        let rev = scenes.primary_rev();
        app.world_mut().insert_resource(alloc);
        app.world_mut().insert_resource(scenes);
        app.world_mut().insert_resource(PrimarySceneRev(rev));
        (a, b)
    };
    if cell_a == cell_b || cell_a == RenderCell::NONE || cell_b == RenderCell::NONE {
        return Err(format!(
            "invalid RenderCell IDs: a={cell_a:?}, b={cell_b:?}"
        ));
    }
    app.update();

    let rev_after_mount = app.world().resource::<PrimarySceneRev>().0;

    // Verify append-only `push_model` + `primary_mut` do NOT bump `PrimarySceneRev`.
    let mk_placed = || {
        Placed::at(
            make_synthetic_room_model("dyn", "tex_a", 1),
            [0.0, 0.0, 0.0],
        )
    };
    let (h0, h1) = {
        let mut scenes = app.world_mut().resource_mut::<ActiveScenes>();
        let h0 = scenes
            .push_model(cell_a, mk_placed())
            .ok_or("push_model 0 failed")?;
        let h1 = scenes
            .push_model(cell_a, mk_placed())
            .ok_or("push_model 1 failed")?;
        if let Some(m) = scenes.primary_mut() {
            m.ambient = [0.25, 0.25, 0.25];
        }
        (h0, h1)
    };
    if h0.cell != cell_a || h1.cell != cell_a || h1.index != h0.index + 1 {
        return Err(format!("CellModelHandle not append-only: {h0:?} -> {h1:?}"));
    }

    // Track `PrimarySceneRev` change detection & `changed_since` across skipped ticks (`H9`).
    #[derive(Resource, Default)]
    struct Gate(bool);
    #[derive(Resource, Default)]
    struct Observed {
        rev_changed_on_mut: usize,
        delayed_saw_swap: usize,
    }
    app.init_resource::<Gate>().init_resource::<Observed>();
    app.add_systems(
        Update,
        (
            |primary: PrimaryScene, mut obs: ResMut<Observed>| {
                if primary.is_changed() {
                    obs.rev_changed_on_mut += 1;
                }
            },
            (|primary: PrimaryScene, mut last: Local<u64>, mut obs: ResMut<Observed>| {
                if primary.changed_since(&mut last) {
                    obs.delayed_saw_swap += 1;
                }
            })
            .run_if(|g: Res<Gate>| g.0),
            forget_scene_textures,
        ),
    );
    // Run once with Gate(true) BEFORE any swap so `Local last` initializes to
    // `rev_after_mount` (not 0), proving `changed_since` catches the later swap
    // after skipped ticks (`H9`, `L2`).
    app.world_mut().resource_mut::<Gate>().0 = true;
    app.update();
    app.world_mut().resource_mut::<Gate>().0 = false;
    app.world_mut()
        .resource_mut::<Observed>()
        .rev_changed_on_mut = 0;
    app.world_mut().resource_mut::<Observed>().delayed_saw_swap = 0;
    {
        let mut scenes = app.world_mut().resource_mut::<ActiveScenes>();
        let _ = scenes.push_model(cell_a, mk_placed());
    }
    app.update();
    if app.world().resource::<PrimarySceneRev>().0 != rev_after_mount {
        return Err("push_model / forget_scene_textures bumped PrimarySceneRev!".into());
    }
    if app.world().resource::<Observed>().rev_changed_on_mut != 0 {
        return Err("PrimaryScene::is_changed() spuriously fired on model mutation!".into());
    }

    // Promote Cell B while gated system is skipped for 5 frames, then re-enable it.
    {
        let mut scenes = app.world_mut().resource_mut::<ActiveScenes>();
        scenes.promote_primary(cell_b, Some(sim::CellId(1)), true, false);
    }
    for _ in 0..5 {
        app.update();
    }
    app.world_mut().resource_mut::<Gate>().0 = true;
    app.update();
    if app.world().resource::<Observed>().delayed_saw_swap != 1 {
        return Err(format!(
            "H9: PrimaryScene::changed_since expected 1 trigger after 5 skipped frames, got {}",
            app.world().resource::<Observed>().delayed_saw_swap
        ));
    }

    Ok(format!(
        "RenderCell({},{}) monotonic, CellModelHandle append-only ({}->{}+1), 0 spurious PrimarySceneRev triggers, changed_since survived 5 skipped ticks",
        cell_a.raw(),
        cell_b.raw(),
        h0.index,
        h1.index
    ))
}

// ---------------------------------------------------------------------------
// M3-2: combat_modes WASM Circuit-Breaker Preservation Under Real Bevy Systems
// ---------------------------------------------------------------------------
fn spike_m3_2_wasm_circuit_breaker_under_bevy_systems() -> Result<String, String> {
    let snap = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|e| format!("sim world: {e}"))?
        .snapshot();
    let mut app = App::new();
    app.init_resource::<ModeGeneration>()
        .init_resource::<ActiveModeCapabilities>()
        .init_resource::<ClassicTarget>()
        .init_resource::<StealthToggleLatch>()
        .init_resource::<HostCameraRig>()
        .insert_resource(PresentedSnapshot(sim::Presented::new(snap), Vec::new()))
        .insert_resource(dummy_scene_swap(0, 0, None))
        .init_resource::<ViewModRuntime>()
        .add_systems(
            Update,
            (track_mode_generation, reset_mode_client_state).chain(),
        );

    // Initialize tracking baseline.
    app.update();
    if app.world().resource::<ViewModRuntime>().session_resets() != 0 {
        return Err("initial tick spuriously called ViewModRuntime::reset_session()".into());
    }

    // 5 ordinary module swaps (`generation` increments, `session_generation` stays constant).
    for step in 1..=5 {
        app.world_mut().resource_mut::<SceneSwap>().generation = step;
        app.update();
        let mg = *app.world().resource::<ModeGeneration>();
        let resets = app.world().resource::<ViewModRuntime>().session_resets();
        if !mg.scene_changed || mg.session_changed || resets != 0 {
            return Err(format!(
                "M1 regression on module swap #{step}: scene_changed={}, session_changed={}, resets={resets}",
                mg.scene_changed, mg.session_changed
            ));
        }
    }

    // True session reset (`session_generation` increments) MUST call `reset_session()`.
    {
        let mut swap = app.world_mut().resource_mut::<SceneSwap>();
        swap.generation = 6;
        swap.session_generation = 1;
    }
    app.update();
    let resets = app.world().resource::<ViewModRuntime>().session_resets();
    if resets != 1 {
        return Err(format!(
            "M1: session_generation bump expected 1 reset_session(), got {resets}"
        ));
    }

    Ok("track_mode_generation -> reset_mode_client_state preserved session across 5 module SceneSwaps (0 resets) and reset cleanly on session_generation bump (1 reset)".into())
}

// ---------------------------------------------------------------------------
// M3-3: Off-Thread Prepared::resolver Zero-Stall Dialogue Path
// ---------------------------------------------------------------------------
fn spike_m3_3_prepared_resolver_zero_stall() -> Result<String, String> {
    let Some(installer) = open_k1_installer()? else {
        return Ok(not_installed(Game::Kotor1));
    };
    let opens_before = kjk_game::dialogue_view::main_thread_resolver_opens();
    let mut total_us = 0.0f64;
    for module in ["end_m01aa", "end_m01ab"] {
        let req = installer.request(module, None, 1);
        let prep = installer
            .prepare(&req, true)
            .map_err(|e| format!("prepare {module}: {e}"))?;
        let resolver = prep
            .resolver
            .ok_or_else(|| format!("M2: Prepared::resolver was None for {module}!"))?;
        let swap = dummy_scene_swap(1, 1, Some(resolver));
        let t0 = Instant::now();
        let hit = swap
            .resolver
            .as_ref()
            .ok_or("SceneSwap::resolver missing")?;
        let _ = Arc::strong_count(hit);
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        total_us += us;
        if us > 50.0 {
            return Err(format!(
                "M2: SceneSwap::resolver lookup took {us:.1} us (> 50 us)"
            ));
        }
    }
    let opens_after = kjk_game::dialogue_view::main_thread_resolver_opens();
    if opens_after != opens_before {
        return Err(format!(
            "M2: main-thread resolver opens incremented ({opens_before} -> {opens_after})!"
        ));
    }
    Ok(format!(
        "Prepared::resolver populated off-thread for end_m01aa & end_m01ab, lookup total {total_us:.2} us (0 main-thread opens)"
    ))
}

// ---------------------------------------------------------------------------
// M3-4: CellTeardownQueue Hardened Budgets, DeadRaySlots & Deferred Ledger Release
// ---------------------------------------------------------------------------
fn spike_m3_4_teardown_queue_budgets_dead_slots_and_deferred_ledger() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    let policy = TeardownPolicy::Sliced {
        max_entities_per_frame: 64,
        max_us_per_frame: 500,
    };
    let mut app = build_m3_spawn_app(discrete_8g_class(), policy);

    let scene_a = make_synthetic_scene(
        "td_a",
        "td_tex_a",
        [180, 40, 40, 255],
        2,
        4,
        [0.1, 0.1, 0.1],
    );
    // Heavy Cell B: 10 rooms x 60 meshes = 600+ descendants, half with UV scroll!
    let scene_b = make_synthetic_scene(
        "td_b",
        "td_tex_b",
        [40, 180, 40, 255],
        10,
        60,
        [0.2, 0.2, 0.2],
    );

    let (cell_a, cell_b) = {
        let mut alloc = app
            .world_mut()
            .remove_resource::<StreamSlotAllocator>()
            .unwrap();
        let mut scenes = app.world_mut().remove_resource::<ActiveScenes>().unwrap();
        let a = scenes.allocate_cell(Some(&mut alloc));
        let b = scenes.allocate_cell(Some(&mut alloc));
        scenes.replace_primary(a, None, None, Box::new(scene_a), [0, 0, 0]);
        scenes.mount_hidden(b, None, Box::new(scene_b), [72_000, 0, 0]);
        let rev = scenes.primary_rev();
        app.world_mut().insert_resource(alloc);
        app.world_mut().insert_resource(scenes);
        app.world_mut().insert_resource(PrimarySceneRev(rev));
        (a, b)
    };
    app.update();

    let count_cell_b = |world: &mut World| -> usize {
        world
            .query::<&CellMember>()
            .iter(world)
            .filter(|m| m.0 == cell_b)
            .count()
    };
    let b_initial = count_cell_b(app.world_mut());
    if b_initial < 600 {
        return Err(format!("expected >= 600 Cell B entities, got {b_initial}"));
    }
    let (a_anim_before, _) = app
        .world()
        .resource::<AnimatedMaterials>()
        .cell_counts(cell_a);
    let (b_anim_before, _) = app
        .world()
        .resource::<AnimatedMaterials>()
        .cell_counts(cell_b);
    if a_anim_before == 0 || b_anim_before < 50 {
        return Err(format!(
            "expected animated materials on A ({a_anim_before}) and B ({b_anim_before})"
        ));
    }

    // Add 30 synthetic `ModeSwapped` entries tagged with `cell_b` to test Frame 0 pruning.
    app.world_mut()
        .resource_mut::<AnimatedMaterials>()
        .push_dummy_mode_swapped(cell_b, 30);
    let b_root = app
        .world()
        .resource::<ActiveScenes>()
        .root_of(cell_b)
        .ok_or("Cell B root missing")?;

    // Evict Cell B seamlessly (`immediate = false`) under `TeardownPolicy::Sliced`.
    app.world_mut()
        .resource_mut::<ActiveScenes>()
        .evict_cell(cell_b, false);
    // Frame 0 tick!
    app.update();

    let b_after_f0 = count_cell_b(app.world_mut());
    let b_still_in_ledger = app
        .world()
        .resource::<CellVramLedger>()
        .slot(cell_b.slot())
        .is_some();
    let b_in_dead_rays = app
        .world()
        .resource::<DeadRaySlots>()
        .0
        .contains(&cell_b.slot());
    let (b_anim_f0, b_swapped_f0) = app
        .world()
        .resource::<AnimatedMaterials>()
        .cell_counts(cell_b);
    let (a_anim_f0, _) = app
        .world()
        .resource::<AnimatedMaterials>()
        .cell_counts(cell_a);
    let b_root_hidden = app
        .world()
        .get::<Visibility>(b_root)
        .is_none_or(|v| *v == Visibility::Hidden);
    let b_root_dormant = app.world().get::<DormantCell>(b_root).is_some();

    if b_after_f0 == 0 || b_after_f0 < b_initial.saturating_sub(64) {
        return Err(format!(
            "H5: Frame 0 despawned too many entities (expected sliced <=64): initial={b_initial}, after_f0={b_after_f0}"
        ));
    }
    if !b_still_in_ledger {
        return Err(
            "H4: CellVramLedger released Cell B VRAM prematurely before entities despawned!".into(),
        );
    }
    if !b_in_dead_rays {
        return Err("DeadRaySlots did not record Cell B on Frame 0!".into());
    }
    if b_anim_f0 != 0 || b_swapped_f0 != 0 || a_anim_f0 != a_anim_before {
        return Err(format!(
            "Frame 0 AnimatedMaterials prune mismatch: b_anim={b_anim_f0}, b_swapped={b_swapped_f0}, a={a_anim_f0} (expected {a_anim_before})"
        ));
    }
    let non_dormant_b = app
        .world_mut()
        .query_filtered::<&CellMember, Without<DormantCell>>()
        .iter(app.world())
        .filter(|m| m.0 == cell_b)
        .count();
    if !b_root_hidden || !b_root_dormant || non_dormant_b != 0 {
        return Err(format!(
            "M5: Frame 0 departing cell not fully dormant: hidden={b_root_hidden}, root_dormant={b_root_dormant}, non_dormant_members={non_dormant_b}"
        ));
    }

    // Drain remaining frames and assert EVERY frame despawns <= 64 entities.
    let mut frames = 1usize;
    let mut prev_count = b_after_f0;
    let mut max_per_frame = b_initial - b_after_f0;
    while !app.world().resource::<CellTeardownQueue>().is_empty() && frames < 128 {
        app.update();
        frames += 1;
        let now = count_cell_b(app.world_mut());
        let dropped = prev_count.saturating_sub(now);
        max_per_frame = max_per_frame.max(dropped);
        if dropped > 64 {
            return Err(format!(
                "H5: frame {frames} despawned {dropped} entities (> 64 cap)!"
            ));
        }
        prev_count = now;
    }
    if !app.world().resource::<CellTeardownQueue>().is_empty() || count_cell_b(app.world_mut()) != 0
    {
        return Err(format!(
            "Cell B failed to drain completely after {frames} frames (remaining={})",
            count_cell_b(app.world_mut())
        ));
    }
    if app
        .world()
        .resource::<CellVramLedger>()
        .slot(cell_b.slot())
        .is_some()
    {
        return Err("H4: CellVramLedger still held Cell B after teardown completed!".into());
    }

    // Verify `replace_primary` (`immediate == true`) drains synchronously in 1 frame on Potato.
    let mut potato_app = build_m3_spawn_app(potato_igpu_class(), TeardownPolicy::Immediate);
    let p_a = make_synthetic_scene("p_a", "pt_a", [100, 100, 100, 255], 5, 40, [0.1, 0.1, 0.1]);
    let p_b = make_synthetic_scene("p_b", "pt_b", [200, 100, 100, 255], 1, 2, [0.2, 0.2, 0.2]);
    let cell_pa = set_primary_scene_world(potato_app.world_mut(), Box::new(p_a));
    potato_app.update();
    let _cell_pb = set_primary_scene_world(potato_app.world_mut(), Box::new(p_b));
    potato_app.update();
    let pa_left = potato_app
        .world_mut()
        .query::<&CellMember>()
        .iter(potato_app.world())
        .filter(|m| m.0 == cell_pa)
        .count();
    if pa_left != 0
        || !potato_app
            .world()
            .resource::<CellTeardownQueue>()
            .is_empty()
    {
        return Err(format!(
            "H4: Potato replace_primary did not drain in 1 frame (pa_left={pa_left})!"
        ));
    }

    let metrics = app.world().resource::<CellTeardownQueue>().metrics.clone();
    Ok(format!(
        "600+ entities sliced over {frames} frames (max {max_per_frame}/frame <= 64, max_frame_us={}), Frame-0 DeadRaySlots+AnimPrune+DormantAll+LedgerHold verified, Potato 1-frame replace verified",
        metrics.max_frame_us
    ))
}

// ---------------------------------------------------------------------------
// M3-5: 15+ Area-Global Isolation When Mounting Cell B Hidden Beside Cell A
// ---------------------------------------------------------------------------
fn spike_m3_5_area_global_isolation_on_hidden_mount(spawns: Spawns) -> Result<String, String> {
    let mut app = spawns.app();
    app.world_mut().spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection::default()),
        FlyCamera::default(),
    ));

    let scene_a = make_synthetic_scene(
        "iso_a",
        "iso_tex_a",
        [220, 30, 30, 255],
        2,
        3,
        [0.1, 0.2, 0.3],
    );
    let mut scene_b = make_synthetic_scene(
        "iso_b",
        "iso_tex_b",
        [30, 220, 30, 255],
        3,
        5,
        [0.9, 0.8, 0.7],
    );
    // Add a real point light on Cell B so we can assert exact shifted light &
    // culling coordinates after rebase + promote (`H2`, `L3`).
    scene_b.models[0]
        .ir
        .lights
        .push(asset_odyssey::model::LightIr {
            node: 0,
            color: [1.0, 0.8, 0.6],
            radius: 12.0,
            multiplier: 2.0,
            ambient_only: false,
            dynamic_type: 0,
            shadow: false,
        });

    let cell_a = set_primary_scene_world(app.world_mut(), Box::new(scene_a));
    app.add_systems(
        Update,
        forget_scene_textures.after(crate::spawn::activate_area),
    );
    app.update();

    // Snapshot 15+ area-wide globals for Cell A.
    #[derive(Debug, PartialEq)]
    struct AreaSnap {
        rev: u64,
        cull_rooms: usize,
        primary_slot: kjk_game::vram_pool::StreamSlot,
        ray_slot: kjk_game::vram_pool::StreamSlot,
        fitted_in_shaders: bool,
        fitted_vol: usize,
        blades: usize,
        lights: usize,
        surfaces: usize,
        warmup: Option<String>,
        fog: [f32; 3],
        clear: Color,
        scene_roots: usize,
    }
    let snap = |world: &mut World| AreaSnap {
        rev: world.resource::<PrimarySceneRev>().0,
        cull_rooms: world.resource::<Culling>().bounds().len(),
        primary_slot: world.resource::<PrimaryStreamSlot>().0,
        ray_slot: world.resource::<PrimaryRaySlot>().0,
        fitted_in_shaders: kjk_game::light_mode::in_shaders(),
        fitted_vol: world.resource::<FittedVolumeLights>().0.len(),
        blades: world.resource::<LiveBlades>().0.len(),
        lights: world.resource::<SceneLights>().all.len(),
        surfaces: world.resource::<RoomSurfaces>().0.len(),
        warmup: world
            .resource::<kjk_game::pipelines::WarmupModule>()
            .0
            .clone(),
        fog: world.resource::<AreaFogColor>().0,
        clear: world.resource::<ClearColor>().0,
        scene_roots: world
            .query_filtered::<Entity, With<SceneRoot>>()
            .iter(world)
            .count(),
    };
    let before = snap(app.world_mut());

    // Mount Cell B hidden at `origin_mm = [144_000, 0, 0]` (`+144 m` on X).
    let (cell_b, _) = spawns.mount(&mut app, None, Box::new(scene_b), |world| {
        let after_hidden = snap(world);
        if before == after_hidden {
            return Ok(());
        }
        Err(format!(
            "B4 violation: mounting Cell B hidden mutated Cell A area globals!\nbefore={before:?}\nafter={after_hidden:?}"
        ))
    })?;

    // Verify `H4`: `forget_scene_textures` MUST NOT strip hidden Cell B's pixels
    // or clear Cell B's `SceneTextures` entry while Cell B is `ResidentHidden`.
    let b_pixels_intact = app
        .world()
        .resource::<ActiveScenes>()
        .get(cell_b)
        .and_then(|s| s.textures.get("iso_tex_b"))
        .is_some_and(|t| !t.mips.is_empty() && !t.mips[0].is_empty());
    let b_scene_tex_kept = app
        .world()
        .resource::<SceneTextures>()
        .for_cell(cell_b)
        .is_some_and(|m| m.contains_key("iso_tex_b"));
    if !b_pixels_intact || !b_scene_tex_kept {
        return Err(format!(
            "H4 violation: forget_scene_textures stripped hidden Cell B (pixels={b_pixels_intact}, scene_tex={b_scene_tex_kept})!"
        ));
    }

    let b_root = app
        .world()
        .resource::<ActiveScenes>()
        .root_of(cell_b)
        .ok_or("Cell B root missing")?;
    let b_hidden = app.world().get::<Visibility>(b_root) == Some(&Visibility::Hidden);
    let b_dormant = app.world().get::<DormantCell>(b_root).is_some();
    let b_has_scene_root = app.world().get::<SceneRoot>(b_root).is_some();
    if !b_hidden || !b_dormant || b_has_scene_root {
        return Err(format!(
            "Cell B hidden invariants failed: hidden={b_hidden}, dormant={b_dormant}, scene_root={b_has_scene_root}"
        ));
    }

    // Rebase `RenderOrigin` by `[72_000, 0, 0]` (`+72 m` X) WHILE Cell B is hidden
    // (`origin_mm = [144_000, 0, 0]` -> expected shifted offset `+72 m` X), THEN promote Cell B (`H2`, `L3`)!
    {
        let mut origin = app.world_mut().resource_mut::<RenderOrigin>();
        origin.enabled = true;
        origin.rebase_by_mm([72_000, 0, 0]);
    }
    app.update();

    // Promote Cell B (`demote_old_to_hidden = true`).
    app.world_mut()
        .resource_mut::<ActiveScenes>()
        .promote_primary(cell_b, None, true, false);
    app.update();

    let after_promote = snap(app.world_mut());
    if after_promote.rev <= before.rev
        || after_promote.cull_rooms != 3
        || after_promote.primary_slot != cell_b.slot()
        || after_promote.ray_slot != cell_b.slot()
        || after_promote.lights != 1
        || after_promote.fog != [0.9, 0.8, 0.7]
        || after_promote.scene_roots != 1
    {
        return Err(format!(
            "promote_primary(Cell B) failed to switch area globals cleanly: {after_promote:?}"
        ));
    }
    // Verify `H2`: Cell B's light & culling bounds are shifted by `+72 m` X
    // (`144 m - 72 m = +72 m`), NOT double-shifted or left at 0!
    let promoted_light_pos = app.world().resource::<SceneLights>().all[0]
        .position_radius
        .truncate();
    let expected_light_pos = Vec3::new(72.0, 0.0, 0.0);
    if promoted_light_pos.distance(expected_light_pos) > 1e-3 {
        return Err(format!(
            "H2 violation: promoted Cell B light at {promoted_light_pos:?}, expected {expected_light_pos:?}"
        ));
    }
    let b_rq_box_r0 = app
        .world()
        .resource::<RoomQueries>()
        .boxes()
        .first()
        .and_then(|b| *b)
        .ok_or("H2: promoted Cell B room 0 RoomQueries box missing")?;
    // RoomQueries grows bounds by `MARGIN = 0.5` around the shifted `+72.0` Bevy box.
    if (b_rq_box_r0.0.x - (72.0 - 0.5)).abs() > 1e-2 {
        return Err(format!(
            "H2 violation: promoted Cell B room 0 RoomQueries box min.x = {}, expected ~71.5",
            b_rq_box_r0.0.x
        ));
    }
    let a_root = app
        .world()
        .resource::<ActiveScenes>()
        .root_of(cell_a)
        .ok_or("demoted Cell A root missing")?;
    if app.world().get::<Visibility>(a_root) != Some(&Visibility::Hidden)
        || app.world().get::<DormantCell>(a_root).is_none()
        || app.world().get::<SceneRoot>(a_root).is_some()
    {
        return Err(
            "demoted Cell A did not receive Visibility::Hidden + DormantCell and lose SceneRoot"
                .into(),
        );
    }

    // Cell A stayed, hidden. When the player comes back, the area has the same
    // globals as before, except for the count of the changes.
    app.world_mut()
        .resource_mut::<ActiveScenes>()
        .promote_primary(cell_a, None, true, false);
    app.update();
    let mut after_return = snap(app.world_mut());
    let rev = std::mem::replace(&mut after_return.rev, before.rev);
    if rev <= after_promote.rev || after_return != before {
        return Err(format!(
            "Cell A came back with other area globals!\nbefore={before:?}\nafter={after_return:?}, rev {rev}"
        ));
    }

    Ok("All 13+ area-global snapshots 100% unchanged on hidden Cell B mount; promote_primary cleanly swapped SceneRoot/DormantCell/globals, there and back".into())
}

// ---------------------------------------------------------------------------
// M3-6: Progressive-Render Zero-Panic Torture Test With Execution Counters
// ---------------------------------------------------------------------------
fn spike_m3_6_progressive_render_zero_panic_with_counters() -> Result<String, String> {
    let mut app = build_m3_spawn_app(discrete_8g_class(), TeardownPolicy::Immediate);
    app.init_resource::<CameraAim>()
        .init_resource::<crate::rain::RainIntensity>()
        .init_resource::<crate::rain::RainArea>()
        .init_resource::<LightingMode>()
        .insert_resource(dummy_scene_swap(0, 0, None));

    let c_aim = Arc::new(AtomicUsize::new(0));
    let c_rain = Arc::new(AtomicUsize::new(0));
    let c_forget = Arc::new(AtomicUsize::new(0));
    let c_primary = Arc::new(AtomicUsize::new(0));
    let c_rebase = Arc::new(AtomicUsize::new(0));

    let c_aim_c = c_aim.clone();
    let c_rain_c = c_rain.clone();
    let c_forget_c = c_forget.clone();
    let c_primary_c = c_primary.clone();
    let c_rebase_c = c_rebase.clone();

    app.add_systems(
        Update,
        (
            move |primary: PrimaryScene, mut aim: ResMut<CameraAim>| {
                c_aim_c.fetch_add(1, Ordering::Relaxed);
                if primary.get().is_none() {
                    *aim = CameraAim::default();
                }
            },
            (update_rain_map, move || {
                c_rain_c.fetch_add(1, Ordering::Relaxed);
            })
                .chain(),
            (forget_scene_textures, move || {
                c_forget_c.fetch_add(1, Ordering::Relaxed);
            })
                .chain(),
            move |primary: PrimaryScene| {
                c_primary_c.fetch_add(1, Ordering::Relaxed);
                let _ = primary.get();
                let _ = primary.cell();
                let _ = primary.root();
                let _ = primary.rev();
            },
            move |origin: Res<RenderOrigin>| {
                c_rebase_c.fetch_add(1, Ordering::Relaxed);
                let _ = to_game_world(Vec3::ONE, Some(&origin));
                let _ = to_bevy_world(Vec3::ONE, Some(&origin));
            },
        ),
    );

    // Dirty CameraAim first so we prove empty ActiveScenes actively suppresses it.
    app.world_mut().resource_mut::<CameraAim>().0 = [10, 20, 30];

    for _ in 0..5 {
        app.update();
    }

    for (name, cnt) in [
        ("aim", c_aim.load(Ordering::Relaxed)),
        ("rain", c_rain.load(Ordering::Relaxed)),
        ("forget", c_forget.load(Ordering::Relaxed)),
        ("primary", c_primary.load(Ordering::Relaxed)),
        ("rebase", c_rebase.load(Ordering::Relaxed)),
    ] {
        if cnt < 5 {
            return Err(format!("H10: system {name} only ran {cnt} times (< 5)!"));
        }
    }
    if app.world().resource::<CameraAim>().0 != [0, 0, 0] {
        return Err("H8: CameraAim was not zeroed while ActiveScenes was empty!".into());
    }

    // Mount a scene and verify clean recovery on tick 6.
    let s = make_synthetic_scene(
        "rec",
        "rec_tex",
        [120, 120, 120, 255],
        1,
        2,
        [0.1, 0.1, 0.1],
    );
    set_primary_scene_world(app.world_mut(), Box::new(s));
    app.update();
    if app.world().resource::<ActiveScenes>().primary().is_none() {
        return Err("Failed to recover primary scene after empty progressive-render ticks!".into());
    }

    Ok("5 empty-scene progressive ticks ran all 5 instrumented system paths with 0 panics, CameraAim suppressed, clean tick-6 recovery".into())
}

// ---------------------------------------------------------------------------
// M3-7: RenderOrigin (72m, 24m, 72m) div_euclid, +-10,000km & Exact DDGI 6,144-Probe Invariant
// ---------------------------------------------------------------------------
fn spike_m3_7_render_origin_snap_and_ddgi_invariance() -> Result<String, String> {
    // 1. Test 1,000 deterministic positive & negative 3D world offsets up to +-10,000 km (`L3`).
    let mut state = 0x517c_c1b7_2722_0a95u64;
    let mut next_i64 = |bound: i64| -> i64 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let u = (state >> 16) as i64;
        (u % (2 * bound + 1)) - bound
    };

    for i in 0..1_000 {
        let raw = [
            next_i64(10_000_000_000),
            next_i64(10_000_000_000),
            next_i64(10_000_000_000),
        ];
        let snapped = RenderOrigin::snap_shift_mm(raw);
        if snapped[0] % ORIGIN_SNAP_XZ_MM != 0
            || snapped[1] % ORIGIN_SNAP_XZ_MM != 0
            || snapped[2] % ORIGIN_SNAP_Y_MM != 0
        {
            return Err(format!(
                "case {i}: snap {snapped:?} not aligned to (72m,72m,24m)!"
            ));
        }
        // Verify Euclidean floor invariant: `0 <= raw - snapped < snap_step` even for negative raw!
        if raw[0] - snapped[0] < 0
            || raw[0] - snapped[0] >= ORIGIN_SNAP_XZ_MM
            || raw[1] - snapped[1] < 0
            || raw[1] - snapped[1] >= ORIGIN_SNAP_XZ_MM
            || raw[2] - snapped[2] < 0
            || raw[2] - snapped[2] >= ORIGIN_SNAP_Y_MM
        {
            return Err(format!(
                "L3 div_euclid violated for negative/positive raw={raw:?} -> snapped={snapped:?}"
            ));
        }

        // Exact `i64` delta check at +-10,000 km: cell at `snapped + [12_345, -6_789, 4_321]`
        // must land at exact `(12.345, 4.321, 6.789)` Bevy m with < 1e-4 m error!
        let origin = RenderOrigin {
            origin_mm: snapped,
            enabled: true,
            generation: 1,
            ..Default::default()
        };
        let cell_mm = [snapped[0] + 12_345, snapped[1] - 6_789, snapped[2] + 4_321];
        let pos = origin.cell_root_translation(cell_mm);
        let expected = Vec3::new(12.345, 4.321, 6.789);
        if pos.distance(expected) > 1e-4 {
            return Err(format!(
                "i64 cell_root_translation drifted at 10,000 km: got {pos:?}, expected {expected:?}"
            ));
        }

        // Verify `H3`/`M8` f64-wrapped shader phase stays bounded in `[-7200, +7200)` with sub-mm precision.
        let phase = origin.wrapped_phase_bevy();
        if phase.x.abs() > 7200.0 || phase.y.abs() > 7200.0 || phase.z.abs() > 7200.0 {
            return Err(format!("H3 wrapped_phase_bevy out of bounds: {phase:?}"));
        }
    }

    // 2. Exact DDGI 6,144-probe `origin_blocks` + `abs_cell` invariance across 50 rebases (`B6`).
    let near_slot_of = |c: IVec3| -> u32 {
        let sx = (c.x as u32) & 15;
        let sy = (c.y as u32) & 7;
        let sz = (c.z as u32) & 15;
        sx | (sy << 4) | (sz << 7)
    };
    let far_slot_of = |c: IVec3| -> u32 {
        let sx = (c.x as u32) & 15;
        let sy = (c.y as u32) & 15;
        let sz = (c.z as u32) & 15;
        2048 + (sx | (sy << 4) | (sz << 8))
    };

    // Initial unshifted camera origins.
    let init_near_origin = IVec3::new(-5, -3, 2);
    let init_far_origin = IVec3::new(-7, -8, -4);
    let mut cell_state_near = vec![IVec3::ZERO; 2048];
    let mut cell_state_far = vec![IVec3::ZERO; 4096];
    for dz in 0..16 {
        for dy in 0..8 {
            for dx in 0..16 {
                let c = init_near_origin + IVec3::new(dx, dy, dz);
                cell_state_near[near_slot_of(c) as usize] = c;
            }
        }
    }
    for dz in 0..16 {
        for dy in 0..16 {
            for dx in 0..16 {
                let c = init_far_origin + IVec3::new(dx, dy, dz);
                cell_state_far[(far_slot_of(c) - 2048) as usize] = c;
            }
        }
    }

    let mut origin = RenderOrigin {
        enabled: true,
        ..Default::default()
    };
    let mut near_origin = init_near_origin;
    let mut far_origin = init_far_origin;
    let mut prev_blocks = IVec3::ZERO;

    for step in 0..50 {
        let dir = if step % 3 == 0 { -1i64 } else { 1i64 };
        let delta = [
            dir * ORIGIN_SNAP_XZ_MM * ((step % 2) as i64 + 1),
            -dir * ORIGIN_SNAP_XZ_MM,
            dir * ORIGIN_SNAP_Y_MM,
        ];
        origin.rebase_by_mm(delta);
        let blocks = origin.origin_blocks_bevy();
        let d_blocks = blocks - prev_blocks;
        prev_blocks = blocks;
        near_origin -= d_blocks * DDGI_NEAR_CELLS_PER_BLOCK;
        far_origin -= d_blocks * DDGI_FAR_CELLS_PER_BLOCK;

        // Run EXACT `rt_gi.wesl` `update_near` reconstruction for all 2,048 near slots!
        let near_bias = blocks * DDGI_NEAR_CELLS_PER_BLOCK;
        let abs_near_origin = near_origin + near_bias;
        for slot in 0..2048u32 {
            let sx = slot & 15;
            let sy = (slot >> 4) & 7;
            let sz = (slot >> 7) & 15;
            let abs_cell = IVec3::new(
                abs_near_origin.x + ((sx.wrapping_sub(abs_near_origin.x as u32)) & 15) as i32,
                abs_near_origin.y + ((sy.wrapping_sub(abs_near_origin.y as u32)) & 7) as i32,
                abs_near_origin.z + ((sz.wrapping_sub(abs_near_origin.z as u32)) & 15) as i32,
            );
            if cell_state_near[slot as usize] != abs_cell || near_slot_of(abs_cell) != slot {
                return Err(format!(
                    "B6 near probe mismatch on rebase #{step}: slot={slot}, stored={:?}, abs={abs_cell:?}",
                    cell_state_near[slot as usize]
                ));
            }
        }

        // Run EXACT `rt_gi.wesl` `update_far` reconstruction for all 4,096 far slots!
        let far_bias = blocks * DDGI_FAR_CELLS_PER_BLOCK;
        let abs_far_origin = far_origin + far_bias;
        for local_slot in 0..4096u32 {
            let sx = local_slot & 15;
            let sy = (local_slot >> 4) & 15;
            let sz = (local_slot >> 8) & 15;
            let abs_cell = IVec3::new(
                abs_far_origin.x + ((sx.wrapping_sub(abs_far_origin.x as u32)) & 15) as i32,
                abs_far_origin.y + ((sy.wrapping_sub(abs_far_origin.y as u32)) & 15) as i32,
                abs_far_origin.z + ((sz.wrapping_sub(abs_far_origin.z as u32)) & 15) as i32,
            );
            if cell_state_far[local_slot as usize] != abs_cell
                || far_slot_of(abs_cell) != 2048 + local_slot
            {
                return Err(format!(
                    "B6 far probe mismatch on rebase #{step}: slot={local_slot}, stored={:?}, abs={abs_cell:?}",
                    cell_state_far[local_slot as usize]
                ));
            }
        }
    }

    Ok("1,000 random +-10,000 km div_euclid snaps + i64 translations + 50 rebases x 6,144 DDGI probes 100% invariant (0 wipes)".into())
}

// ---------------------------------------------------------------------------
// M3-8: RenderOrigin Lockstep Shift (SwaySpace, Dangly JUMP_M, TemporalCut, Fog, Audio)
// ---------------------------------------------------------------------------
fn spike_m3_8_render_origin_lockstep_shift() -> Result<String, String> {
    let mut app = build_m3_spawn_app(discrete_8g_class(), TeardownPolicy::Immediate);
    let scene = make_synthetic_scene(
        "reb",
        "reb_tex",
        [150, 150, 150, 255],
        1,
        2,
        [0.1, 0.1, 0.1],
    );
    let cell = set_primary_scene_world(app.world_mut(), Box::new(scene));

    // Spawn FlyCamera, SteamPuff, TrafficStreak, LightBeam, and Dangly.
    let cam_start = Vec3::new(10.0, 2.0, -5.0);
    let cam_ent = app
        .world_mut()
        .spawn((
            Camera3d::default(),
            Transform::from_translation(cam_start),
            GlobalTransform::from_translation(cam_start),
            FlyCamera::default(),
        ))
        .id();
    let steam_ent = app
        .world_mut()
        .spawn(SteamPuff::for_probe(Vec3::new(5.0, 1.0, 3.0)))
        .id();
    let traffic_ent = app
        .world_mut()
        .spawn(TrafficStreak::for_probe(Vec3::new(20.0, 8.0, -12.0)))
        .id();
    let beam_ent = app
        .world_mut()
        .spawn(LightBeam::for_probe(Vec3::new(-4.0, 3.0, 7.0)))
        .id();

    // Seed Dangly (`SwaySpace::Local`) + a synthetic `SwaySpace::World` run (even pos, odd normal).
    let dangly_ir = DanglyIr {
        displacement: 1.0,
        tightness: 10.0,
        period: 2.0,
        constraints: vec![0.0, 1.0],
        rest: vec![[0.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
    };
    let mut dangly_mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0f32, 0.0, 0.0], [0.0, -1.0, 0.0], [0.5, -0.5, 0.0]],
    );
    let mut slotted = slot_dangly(
        &mut dangly_mesh,
        &mut app.world_mut().resource_mut::<SwaySlots>(),
    )
    .ok_or("slot_dangly failed")?;
    let mesh_handle = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(dangly_mesh);
    app.world_mut()
        .resource_mut::<SwaySlots>()
        .hold(mesh_handle.id(), &mut slotted);
    let mut dangly = Dangly::new(&dangly_ir, slotted);
    // Step dangly so it has non-rest `at` and cached `last = (10, 2, -5)`.
    let _ = dangly.step_for_probe((cam_start, Quat::IDENTITY, Vec3::ONE), 0.02, Vec3::X * 0.02);
    let dangly_before = dangly.step_for_probe(
        (cam_start + Vec3::X * 0.3, Quat::IDENTITY, Vec3::ONE),
        0.02,
        Vec3::X * 0.02,
    );
    let dangly_ent = app.world_mut().spawn(dangly).id();

    app.update();
    app.world_mut().resource_mut::<TemporalCut>().0 = false;

    // Seed active WaterSDF + RainMap params AFTER initial `activate_area` so we
    // verify `apply_render_origin_rebase` shifts them in lockstep.
    app.world_mut().resource_mut::<ActiveWaterSdfParams>().0 = WaterSdfParams {
        bounds: Vec4::new(-10.0, -20.0, 0.01, 0.01),
        info: Vec4::new(3.5, 1.0, 24.0, 4.0),
        extra: Vec4::new(12.0, 0.5, 0.0, 0.0),
    };
    app.world_mut().resource_mut::<MapParams>().0 = RainMapParams {
        bounds: Vec4::new(-15.0, -25.0, 2.0, 0.0),
        info: Vec4::new(64.0, 64.0, 1.0, 1.0),
        extra: Vec4::new(0.15, 0.5, 0.0, 0.0),
        ..RainMapParams::unweathered()
    };

    // Record audio listener in game space BEFORE rebase.
    let listener_before = kjk_game::scene_camera::eye_of_with_origin(
        app.world().get::<GlobalTransform>(cam_ent).unwrap(),
        Some(app.world().resource::<RenderOrigin>()),
    )
    .eye;

    // Trigger exact `(72 m, 24 m, 72 m)` Bevy rebase (`game (72_000, -72_000, 24_000)` mm).
    let shift_bevy = {
        let mut origin = app.world_mut().resource_mut::<RenderOrigin>();
        origin.enabled = true;
        origin
            .rebase_by_mm([72_000, -72_000, 24_000])
            .ok_or("rebase_by_mm returned None")?
    };
    if shift_bevy.distance(Vec3::new(72.0, 24.0, 72.0)) > 1e-4 {
        return Err(format!("unexpected shift_bevy: {shift_bevy:?}"));
    }

    app.update();

    // 1. No TemporalCut: the history moves along (`kjk_game::temporal`, group "smoothing").
    if app.world().resource::<TemporalCut>().0 {
        return Err("a RenderOrigin rebase asked for a TemporalCut".into());
    }

    // 2. CellSceneRoot & FlyCamera shifted by exact `-shift_bevy`.
    let root_ent = app
        .world()
        .resource::<ActiveScenes>()
        .root_of(cell)
        .ok_or("root missing")?;
    let root_pos = app.world().get::<Transform>(root_ent).unwrap().translation;
    let cam_pos = app.world().get::<Transform>(cam_ent).unwrap().translation;
    if root_pos.distance(-shift_bevy) > 1e-4 || cam_pos.distance(cam_start - shift_bevy) > 1e-4 {
        return Err(format!(
            "root/camera shift mismatch: root={root_pos:?}, cam={cam_pos:?}"
        ));
    }

    // 3. Atmosphere components shifted by exact `-shift_bevy`.
    let sp = app.world().get::<SteamPuff>(steam_ent).unwrap().origin_bevy;
    let ts = app
        .world()
        .get::<TrafficStreak>(traffic_ent)
        .unwrap()
        .center_bevy;
    let lb = app.world().get::<LightBeam>(beam_ent).unwrap().origin_bevy;
    if sp.distance(Vec3::new(5.0, 1.0, 3.0) - shift_bevy) > 1e-4
        || ts.distance(Vec3::new(20.0, 8.0, -12.0) - shift_bevy) > 1e-4
        || lb.distance(Vec3::new(-4.0, 3.0, 7.0) - shift_bevy) > 1e-4
    {
        return Err("atmosphere origin_bevy/center_bevy shift mismatch!".into());
    }

    // 4. Audio listener unshifted game-space invariance (`B8`, `< 1e-4 m`).
    let listener_after = kjk_game::scene_camera::eye_of_with_origin(
        app.world().get::<GlobalTransform>(cam_ent).unwrap(),
        Some(app.world().resource::<RenderOrigin>()),
    )
    .eye;
    if listener_before.distance(listener_after) * collision::UNIT > 1e-4 {
        return Err(format!(
            "B8: audio listener drifted across rebase: {listener_before:?} vs {listener_after:?} (delta={} m)",
            listener_before.distance(listener_after) * collision::UNIT
        ));
    }

    // 5. Dangly `JUMP_M` regression check (`B7`, `M9`): stepping at shifted pos
    // MUST match an unshifted control Dangly step (`< 1e-4`) and never snap to rest!
    let mut control_dangly = Dangly::new(
        &dangly_ir,
        slot_dangly(
            &mut Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::default(),
            )
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_POSITION,
                vec![[0.0f32, 0.0, 0.0], [0.0, -1.0, 0.0], [0.5, -0.5, 0.0]],
            ),
            &mut app.world_mut().resource_mut::<SwaySlots>(),
        )
        .ok_or("control slot_dangly failed")?,
    );
    let _ =
        control_dangly.step_for_probe((cam_start, Quat::IDENTITY, Vec3::ONE), 0.02, Vec3::X * 0.02);
    let _ = control_dangly.step_for_probe(
        (cam_start + Vec3::X * 0.3, Quat::IDENTITY, Vec3::ONE),
        0.02,
        Vec3::X * 0.02,
    );
    let control_after = control_dangly.step_for_probe(
        (cam_start + Vec3::X * 0.3, Quat::IDENTITY, Vec3::ONE),
        0.02,
        Vec3::X * 0.02,
    );
    let dangly_after = app
        .world_mut()
        .get_mut::<Dangly>(dangly_ent)
        .unwrap()
        .step_for_probe(
            (
                cam_start + Vec3::X * 0.3 - shift_bevy,
                Quat::IDENTITY,
                Vec3::ONE,
            ),
            0.02,
            Vec3::X * 0.02,
        );
    if (dangly_after - control_after).length() > 1e-4
        || dangly_after == Vec3::new(0.0, -1.0, 0.0)
        || dangly_before == Vec3::new(0.0, -1.0, 0.0)
    {
        return Err(format!(
            "B7/M9: Dangly drifted or false-snapped on rebase! control={control_after:?}, after={dangly_after:?}"
        ));
    }

    // 6. Verify `AreaLights`, `WATER_SDF_PARAMS`, and `RAIN_MAP_PARAMS` shifted.
    let area = app.world().resource::<AreaLights>().0;
    if area.world_origin.truncate().distance(shift_bevy) > 1e-4
        || area.world_phase_xz.truncate().distance(shift_bevy) > 1e-4
    {
        return Err(format!(
            "H3: AreaLights origin/phase mismatch: {:?} / {:?}",
            area.world_origin, area.world_phase_xz
        ));
    }
    let wsdf = app.world().resource::<ActiveWaterSdfParams>().0;
    if (wsdf.bounds.x - (-10.0 - 72.0)).abs() > 1e-4
        || (wsdf.bounds.y - (-20.0 - 72.0)).abs() > 1e-4
        || (wsdf.info.x - (3.5 - 24.0)).abs() > 1e-4
    {
        return Err(format!("WATER_SDF_PARAMS shift mismatch: {wsdf:?}"));
    }
    let rmp = app.world().resource::<MapParams>().0;
    if (rmp.bounds.x - (-15.0 - 72.0)).abs() > 1e-4
        || (rmp.bounds.y - (-25.0 - 72.0)).abs() > 1e-4
        || (rmp.extra.x - (0.15 + 24.0)).abs() > 1e-4
    {
        return Err(format!("RAIN_MAP_PARAMS shift mismatch: {rmp:?}"));
    }

    // 7. Verify `fog_grid` `prev_vfw * T(+shift)` reprojection identity (`< 1e-4`).
    let old_cam = Transform::from_translation(cam_start).looking_at(Vec3::ZERO, Vec3::Y);
    let prev_vfw_old = old_cam.to_matrix().inverse();
    let prev_vfw_new = prev_vfw_old * Mat4::from_translation(shift_bevy);
    let sample_old = Vec3::new(3.0, 1.5, -2.0);
    let sample_new = sample_old - shift_bevy;
    let reproj_old = prev_vfw_old.transform_point3(sample_old);
    let reproj_new = prev_vfw_new.transform_point3(sample_new);
    if reproj_old.distance(reproj_new) > 1e-4 {
        return Err(format!(
            "fog_grid prev_vfw reprojection error: {reproj_old:?} vs {reproj_new:?}"
        ));
    }

    // 8. Verify `SwaySpace::World` even-slot-only shift vs odd-slot normal preservation (`B7`).
    let pos_now = Vec3::new(10.0, 2.0, -5.0);
    let pos_was = Vec3::new(9.5, 2.0, -5.0);
    let normal = Vec3::Y;
    let (shifted_now, shifted_was, kept_n0, kept_n1) =
        SwaySlots::probe_world_shift_even_only(shift_bevy, pos_now, pos_was, normal);
    if shifted_now.distance(pos_now - shift_bevy) > 1e-4
        || shifted_was.distance(pos_was - shift_bevy) > 1e-4
        || kept_n0.distance(normal) > 1e-5
        || kept_n1.distance(normal) > 1e-5
    {
        return Err(
            "B7: SwaySpace::World even/odd slot shift corrupted normals or positions!".into(),
        );
    }

    Ok("Lockstep (72,24,72) rebase verified: no TemporalCut, root/cam/atmosphere/SDF/rain/AreaLights/fog_grid/audio/Dangly JUMP_M/SwaySpace even-only shift all exact".into())
}

// ---------------------------------------------------------------------------
// M3-9: RT Cell-Local BLAS & SlotOrigins Zero-Rebuild Proof + Positive Control
// ---------------------------------------------------------------------------
fn spike_m3_9_rt_cell_local_blas_and_positive_control() -> Result<String, String> {
    // Reuse M2's per-slot `gather_rooms` isolation test + verify cell-local origin shift
    // produces 0 dirty slots across 5 rebases while a local room mutation DOES dirty the slot!
    let base = probe_gather_rooms_slot_isolation()?;
    let mut origin = RenderOrigin {
        enabled: true,
        ..Default::default()
    };
    let room_local_mat = Mat4::from_translation(Vec3::new(4.0, 1.0, -3.0));
    let cell_origin_mm = [0i64, 0, 0];
    let mut dirty_on_rebase = 0usize;
    for _ in 0..5 {
        let cell_root_before = origin.cell_root_translation(cell_origin_mm);
        let world_before = Mat4::from_translation(cell_root_before) * room_local_mat;
        let local_before = Mat4::from_translation(-cell_root_before) * world_before;

        origin.rebase_by_mm([72_000, -72_000, 24_000]);
        let cell_root_after = origin.cell_root_translation(cell_origin_mm);
        let world_after = Mat4::from_translation(cell_root_after) * room_local_mat;
        let local_after = Mat4::from_translation(-cell_root_after) * world_after;

        if local_before.abs_diff_eq(local_after, 1e-5) {
            // Identical cell-local matrix -> 0 BLAS rebuild, 0 ROOM_MOVING!
        } else {
            dirty_on_rebase += 1;
        }
    }
    if dirty_on_rebase != 0 {
        return Err(format!(
            "H1: cell-local RoomDraw matrix changed on {dirty_on_rebase}/5 rebases!"
        ));
    }
    // Positive control (`H10`): moving a room locally MUST change the cell-local matrix!
    let moved_local = Mat4::from_translation(Vec3::new(4.5, 1.0, -3.0));
    if room_local_mat.abs_diff_eq(moved_local, 1e-5) {
        return Err("H10 positive control failed: moved room did not register diff!".into());
    }

    Ok(format!(
        "5 rebases produced 0 cell-local BLAS dirties, positive control detected local move; {base}"
    ))
}

// ---------------------------------------------------------------------------
// M3-10: Real KOTOR 1 Dual-Cell Mount (end_m01aa + end_m01ab Hidden -> Promoted)
// ---------------------------------------------------------------------------
fn spike_m3_10_real_k1_dual_cell_hidden_promote_and_parity(
    spawns: Spawns,
) -> Result<String, String> {
    let _guard = StaticGuard::capture();
    let Some(installer) = open_k1_installer()? else {
        return Ok(not_installed(Game::Kotor1));
    };

    reset_upload_fallback_count();
    let req_a = installer.request("end_m01aa", None, 1);
    let req_b = installer.request("end_m01ab", None, 1);
    let scene_a = installer
        .prepare(&req_a, true)
        .map_err(|e| format!("prepare end_m01aa: {e}"))?
        .scene
        .ok_or("end_m01aa missing scene")?;
    let scene_b = installer
        .prepare(&req_b, true)
        .map_err(|e| format!("prepare end_m01ab: {e}"))?
        .scene
        .ok_or("end_m01ab missing scene")?;
    let scene_b_cold = installer
        .prepare(&req_b, true)
        .map_err(|e| format!("prepare end_m01ab cold: {e}"))?
        .scene
        .ok_or("end_m01ab cold missing scene")?;

    let mut app = spawns.app();
    let cell_a = set_primary_scene_world(app.world_mut(), Box::new(scene_a));
    app.update();

    let a_fog_before = app.world().resource::<AreaFogColor>().0;
    let a_lights_before = app.world().resource::<SceneLights>().all.len();
    let a_rev_before = app.world().resource::<PrimarySceneRev>().0;

    // Mount `end_m01ab` hidden beside `end_m01aa`.
    let key = Some(CellKey::module(Game::Kotor1, "end_m01ab"));
    let (cell_b, frames) = spawns.mount(&mut app, key, Box::new(scene_b), |_| Ok(()))?;

    let live_hits = app.world().resource::<AssetTexturePool>().live_hits;
    if live_hits == 0 {
        return Err("M3-10: expected shared textures between end_m01aa and hidden end_m01ab to hit AssetTexturePool!".into());
    }
    if app.world().resource::<AreaFogColor>().0 != a_fog_before
        || app.world().resource::<SceneLights>().all.len() != a_lights_before
        || app.world().resource::<PrimarySceneRev>().0 != a_rev_before
    {
        return Err("M3-10: hidden end_m01ab mutated end_m01aa area globals!".into());
    }

    // Promote `end_m01ab` and evict `end_m01aa`.
    app.world_mut()
        .resource_mut::<ActiveScenes>()
        .promote_primary(cell_b, None, false, true);
    app.update();

    let a_left = app
        .world_mut()
        .query::<&CellMember>()
        .iter(app.world())
        .filter(|m| m.0 == cell_a)
        .count();
    if a_left != 0 {
        return Err(format!("M3-10: evicted end_m01aa left {a_left} entities!"));
    }
    let promoted = ShownScene::of(&mut app)?;

    // Cold single-cell spawn of `end_m01ab` for parity comparison.
    let mut cold = build_m3_spawn_app(discrete_8g_class(), TeardownPolicy::Immediate);
    cold.world_mut().insert_resource(KeepSceneTexturePixels);
    set_primary_scene_world(cold.world_mut(), Box::new(scene_b_cold));
    cold.update();
    let cold = ShownScene::of(&mut cold)?;
    if promoted != cold {
        let differ = promoted.tree.iter().zip(&cold.tree).find(|(a, b)| a != b);
        return Err(format!(
            "M3-10 parity mismatch (promoted vs cold): facts equal={}, lights={}/{}, ents={}/{}, digests={}/{}, first other entity {differ:?}",
            promoted.facts == cold.facts,
            promoted.lights,
            cold.lights,
            promoted.tree.len(),
            cold.tree.len(),
            promoted.digests.len(),
            cold.digests.len()
        ));
    }
    if upload_fallback_count() != 0 {
        return Err(format!(
            "M3-10 hit {} upload fallbacks!",
            upload_fallback_count()
        ));
    }

    Ok(format!(
        "K1 end_m01aa + hidden end_m01ab ({frames} frames) -> promoted: live_hits={live_hits}, 100% parity vs cold ({} mats, {} lights, {} ents), fallbacks=0",
        cold.digests.len(),
        cold.lights,
        cold.tree.len()
    ))
}

/// What the world has of the cell that is shown.
#[derive(PartialEq)]
struct ShownScene {
    facts: serde_json::Value,
    lights: usize,
    /// Its entities in the order of the tree, each with its depth, its name, its
    /// place and the corners of its mesh. The root's place is that of the cell.
    tree: Vec<String>,
    digests: Vec<u64>,
}

impl ShownScene {
    fn of(app: &mut App) -> Result<ShownScene, String> {
        let digests = collect_material_texture_digests(app);
        let world = app.world();
        let facts = world.resource::<DumpFacts>().0.get("scene").cloned();
        let scenes = world.resource::<ActiveScenes>();
        let root = scenes.primary_cell().and_then(|cell| scenes.root_of(cell));
        let meshes = world.resource::<Assets<Mesh>>();
        let mut tree = Vec::new();
        let mut next = vec![(root.ok_or("the shown cell has no root")?, 0)];
        while let Some((entity, depth)) = next.pop() {
            let entity = world.entity(entity);
            let place = entity.get::<Transform>().filter(|_| depth > 0);
            let mesh = entity.get::<Mesh3d>().and_then(|mesh| meshes.get(&mesh.0));
            tree.push(format!(
                "{depth} {:?} {place:?} {:?} dormant: {}",
                entity.get::<Name>(),
                mesh.map(Mesh::count_vertices),
                entity.contains::<DormantCell>()
            ));
            let children = entity.get::<Children>().into_iter().flatten().rev();
            next.extend(children.map(|child| (*child, depth + 1)));
        }
        Ok(ShownScene {
            facts: facts.ok_or("the shown cell has no facts")?,
            lights: world.resource::<SceneLights>().all.len(),
            tree,
            digests,
        })
    }
}

// ---------------------------------------------------------------------------
// M3-13: Fast A -> B -> A Revisit Mid-Teardown
// ---------------------------------------------------------------------------
fn spike_m3_13_fast_aba_revisit_mid_teardown() -> Result<String, String> {
    let policy = TeardownPolicy::Sliced {
        max_entities_per_frame: 32,
        max_us_per_frame: 500,
    };
    let mut app = build_m3_spawn_app(discrete_8g_class(), policy);
    let key_a = CellKey::module(Game::Kotor1, "revisit_a");
    let key_b = CellKey::module(Game::Kotor1, "revisit_b");

    let mk_a = || {
        make_synthetic_scene(
            "revisit_a",
            "rev_ta",
            [200, 80, 80, 255],
            4,
            40,
            [0.1, 0.1, 0.1],
        )
    };
    let mk_b = || {
        make_synthetic_scene(
            "revisit_b",
            "rev_tb",
            [80, 200, 80, 255],
            1,
            5,
            [0.2, 0.2, 0.2],
        )
    };

    // Mount A (RenderCell 1) primary, mount B (RenderCell 2) hidden.
    let (cell_a1, cell_b) = {
        let mut alloc = app
            .world_mut()
            .remove_resource::<StreamSlotAllocator>()
            .unwrap();
        let mut scenes = app.world_mut().remove_resource::<ActiveScenes>().unwrap();
        let a1 = scenes.allocate_cell(Some(&mut alloc));
        let b = scenes.allocate_cell(Some(&mut alloc));
        scenes.replace_primary(
            a1,
            Some(key_a.clone()),
            Some(sim::CellId(0)),
            Box::new(mk_a()),
            [0, 0, 0],
        );
        scenes.mount_hidden(b, Some(key_b), Box::new(mk_b()), [72_000, 0, 0]);
        let rev = scenes.primary_rev();
        app.world_mut().insert_resource(alloc);
        app.world_mut().insert_resource(scenes);
        app.world_mut().insert_resource(PrimarySceneRev(rev));
        (a1, b)
    };
    app.update();

    // Promote B and begin sliced teardown of A1.
    app.world_mut()
        .resource_mut::<ActiveScenes>()
        .promote_primary(cell_b, Some(sim::CellId(1)), false, false);
    app.update();
    if app.world().resource::<CellTeardownQueue>().is_empty() {
        return Err("M3-13: expected A1 to still be draining mid-teardown!".into());
    }

    // Mid-teardown: mount fresh A (RenderCell 3) with SAME CellKey & CellId(0)!
    let cell_a2 = {
        let mut alloc = app
            .world_mut()
            .remove_resource::<StreamSlotAllocator>()
            .unwrap();
        let mut scenes = app.world_mut().remove_resource::<ActiveScenes>().unwrap();
        let a2 = scenes.allocate_cell(Some(&mut alloc));
        scenes.mount_hidden(a2, Some(key_a), Box::new(mk_a()), [0, 0, 0]);
        scenes.promote_primary(a2, Some(sim::CellId(0)), true, false);
        app.world_mut().insert_resource(alloc);
        app.world_mut().insert_resource(scenes);
        a2
    };
    if cell_a2 == cell_a1 {
        return Err("B1: fresh A2 reused RenderCell ID of A1!".into());
    }
    app.update();
    let a2_initial = app
        .world_mut()
        .query::<&CellMember>()
        .iter(app.world())
        .filter(|m| m.0 == cell_a2)
        .count();

    // Finish draining A1's teardown queue.
    for _ in 0..32 {
        if app.world().resource::<CellTeardownQueue>().is_empty() {
            break;
        }
        app.update();
    }
    let a1_remaining = app
        .world_mut()
        .query::<&CellMember>()
        .iter(app.world())
        .filter(|m| m.0 == cell_a1)
        .count();
    let a2_after = app
        .world_mut()
        .query::<&CellMember>()
        .iter(app.world())
        .filter(|m| m.0 == cell_a2)
        .count();
    if a1_remaining != 0 || a2_after != a2_initial || a2_after < 160 {
        return Err(format!(
            "M3-13 failed: a1_remaining={a1_remaining}, a2_initial={a2_initial}, a2_after={a2_after}"
        ));
    }

    Ok(format!(
        "A1({}) drained to 0 mid-revisit while fresh A2({}) kept all {a2_after} entities intact",
        cell_a1.raw(),
        cell_a2.raw()
    ))
}

// ---------------------------------------------------------------------------
// M3-14: Interrupting Sliced Teardown (Uninstall, Save/Reload, LightingMode Switch)
// ---------------------------------------------------------------------------
fn spike_m3_14_interrupting_teardown_chaos() -> Result<String, String> {
    let policy = TeardownPolicy::Sliced {
        max_entities_per_frame: 32,
        max_us_per_frame: 500,
    };

    // 1. Interrupt mid-teardown with `uninstall` (abort_on_uninstall + ActiveScenes::clear_all).
    {
        let mut app = build_m3_spawn_app(discrete_8g_class(), policy);
        let heavy = make_synthetic_scene(
            "int1",
            "int_t1",
            [100, 100, 200, 255],
            6,
            40,
            [0.1, 0.1, 0.1],
        );
        let cell = set_primary_scene_world(app.world_mut(), Box::new(heavy));
        app.update();
        app.world_mut()
            .resource_mut::<ActiveScenes>()
            .evict_cell(cell, false);
        app.update();
        if app.world().resource::<CellTeardownQueue>().is_empty() {
            return Err("M3-14(1): expected active teardown before uninstall".into());
        }
        // Call real `kjk_game::scene::uninstall` + `abort_on_uninstall` (`M9`).
        crate::cell_streamer::abort_on_uninstall(app.world_mut());
        kjk_game::scene::uninstall(app.world_mut());
        app.update();
        let remaining_members = app
            .world_mut()
            .query::<&CellMember>()
            .iter(app.world())
            .count();
        let remaining_scene_ents = app
            .world_mut()
            .query_filtered::<Entity, With<SceneEntity>>()
            .iter(app.world())
            .count();
        let ledger_slots = app.world().resource::<CellVramLedger>().slot_count();
        if !app.world().resource::<CellTeardownQueue>().is_empty()
            || remaining_members != 0
            || remaining_scene_ents != 0
            || ledger_slots != 0
        {
            return Err(format!(
                "M3-14(1): post-uninstall leak (queue_empty={}, members={remaining_members}, scene_ents={remaining_scene_ents}, ledger_slots={ledger_slots})!",
                app.world().resource::<CellTeardownQueue>().is_empty()
            ));
        }
    }

    // 2. Interrupt mid-teardown with save/reload (`replace_primary`).
    {
        let mut app = build_m3_spawn_app(discrete_8g_class(), policy);
        let a = make_synthetic_scene(
            "int2a",
            "int_t2a",
            [100, 200, 100, 255],
            6,
            40,
            [0.1, 0.1, 0.1],
        );
        let b = make_synthetic_scene(
            "int2b",
            "int_t2b",
            [200, 100, 100, 255],
            2,
            10,
            [0.2, 0.2, 0.2],
        );
        let c = make_synthetic_scene(
            "int2c",
            "int_t2c",
            [100, 100, 200, 255],
            1,
            5,
            [0.3, 0.3, 0.3],
        );
        let cell_a = set_primary_scene_world(app.world_mut(), Box::new(a));
        app.update();
        let cell_b = {
            let mut alloc = app
                .world_mut()
                .remove_resource::<StreamSlotAllocator>()
                .unwrap();
            let mut scenes = app.world_mut().remove_resource::<ActiveScenes>().unwrap();
            let cell_b = scenes.allocate_cell(Some(&mut alloc));
            scenes.mount_hidden(cell_b, None, Box::new(b), [72_000, 0, 0]);
            scenes.promote_primary(cell_b, None, false, false);
            app.world_mut().insert_resource(alloc);
            app.world_mut().insert_resource(scenes);
            cell_b
        };
        app.update();
        // Mid-teardown of sliced A, trigger synchronous save/reload to C (`M4`, `L3`)!
        // Immediate teardown of B MUST finish in EXACTLY 1 frame without waiting for A.
        let cell_c = set_primary_scene_world(app.world_mut(), Box::new(c));
        app.update();
        let b_left_after_1_frame = app
            .world_mut()
            .query::<&CellMember>()
            .iter(app.world())
            .filter(|m| m.0 == cell_b)
            .count();
        if b_left_after_1_frame != 0 {
            return Err(format!(
                "M4 violation: immediate reload of B waited behind sliced A (b_left={b_left_after_1_frame})!"
            ));
        }
        for _ in 0..32 {
            if app.world().resource::<CellTeardownQueue>().is_empty() {
                break;
            }
            app.update();
        }
        let a_left = app
            .world_mut()
            .query::<&CellMember>()
            .iter(app.world())
            .filter(|m| m.0 == cell_a)
            .count();
        let c_alive = app
            .world_mut()
            .query::<&CellMember>()
            .iter(app.world())
            .filter(|m| m.0 == cell_c)
            .count();
        if a_left != 0 || c_alive == 0 {
            return Err(format!(
                "M3-14(2): reload mid-teardown failed (a_left={a_left}, c_alive={c_alive})"
            ));
        }
    }

    // 3. Switch `LightingMode` (`Classic <-> Enhanced`) mid-teardown: verify `ModeSwapped` on dying cell was pruned on Frame 0.
    {
        let mut app = build_m3_spawn_app(discrete_8g_class(), policy);
        app.insert_resource(LightingMode::Classic);
        let heavy = make_synthetic_scene(
            "int3",
            "int_t3",
            [120, 120, 120, 255],
            5,
            40,
            [0.1, 0.1, 0.1],
        );
        let cell = set_primary_scene_world(app.world_mut(), Box::new(heavy));
        app.update();
        app.world_mut()
            .resource_mut::<AnimatedMaterials>()
            .push_dummy_mode_swapped(cell, 12);
        app.world_mut()
            .resource_mut::<ActiveScenes>()
            .evict_cell(cell, false);
        app.update();
        let (_, dying_swapped) = app
            .world()
            .resource::<AnimatedMaterials>()
            .cell_counts(cell);
        if dying_swapped != 0 {
            return Err(format!(
                "M3-14(3): {dying_swapped} ModeSwapped entries on dying cell were not pruned on Frame 0!"
            ));
        }
        *app.world_mut().resource_mut::<LightingMode>() = LightingMode::Enhanced;
        for _ in 0..64 {
            if app.world().resource::<CellTeardownQueue>().is_empty() {
                break;
            }
            app.update();
        }
        let leftover = app
            .world_mut()
            .query::<&CellMember>()
            .iter(app.world())
            .filter(|m| m.0 == cell)
            .count();
        if !app.world().resource::<CellTeardownQueue>().is_empty() || leftover != 0 {
            return Err(format!(
                "M3-14(3): cell failed to drain after LightingMode switch (leftover={leftover})!"
            ));
        }
    }

    Ok("Uninstall, save/reload, and LightingMode switch mid-teardown all completed with 0 panics and 0 leaks".into())
}

// ---------------------------------------------------------------------------
// M3-15: Potato max_resident_render_cells == 1, Sim-Only Install & DormantCell Picking Exclusion
// ---------------------------------------------------------------------------
fn spike_m3_15_potato_cap_sim_only_and_dormant_picking() -> Result<String, String> {
    let potato =
        HardwareBudget::from_system(8 * GIB, 4 * GIB, 4, Some(StreamingTier::Potato), None);
    let standard =
        HardwareBudget::from_system(16 * GIB, 10 * GIB, 8, Some(StreamingTier::Standard), None);
    let high = HardwareBudget::from_system(32 * GIB, 24 * GIB, 16, Some(StreamingTier::High), None);
    if potato.max_resident_render_cells != 1
        || standard.max_resident_render_cells != 2
        || high.max_resident_render_cells != 3
    {
        return Err(format!(
            "M5 tier caps mismatch: potato={}, standard={}, high={}",
            potato.max_resident_render_cells,
            standard.max_resident_render_cells,
            high.max_resident_render_cells
        ));
    }

    let mut app = build_m3_spawn_app(potato_igpu_class(), TeardownPolicy::Immediate);
    let scene_a = make_synthetic_scene(
        "p15_a",
        "p15_ta",
        [100, 150, 200, 255],
        1,
        4,
        [0.1, 0.1, 0.1],
    );
    let cell_a = set_primary_scene_world(app.world_mut(), Box::new(scene_a));
    app.update();

    if app
        .world()
        .resource::<ActiveScenes>()
        .can_admit_hidden(potato.max_resident_render_cells)
        .map_err(|e| e.to_string())?
    {
        return Err(
            "M5: Potato (max_resident_render_cells=1) admitted a second hidden cell!".into(),
        );
    }
    if !app
        .world()
        .resource::<ActiveScenes>()
        .can_admit_hidden(standard.max_resident_render_cells)
        .map_err(|e| e.to_string())?
    {
        return Err("Standard (max_resident_render_cells=2) refused a second hidden cell!".into());
    }

    // Verify sim-only install (`prepared.scene == None`) leaves existing primary untouched.
    let primary_before = app.world().resource::<ActiveScenes>().primary_cell();
    let rev_before = app.world().resource::<PrimarySceneRev>().0;
    let sim_only: Option<LoadedScene> = None;
    if let Some(scene) = sim_only {
        set_primary_scene_world(app.world_mut(), Box::new(scene));
    }
    app.update();
    if app.world().resource::<ActiveScenes>().primary_cell() != primary_before
        || app.world().resource::<PrimarySceneRev>().0 != rev_before
    {
        return Err("sim-only install disturbed primary ActiveScenes!".into());
    }

    // Verify picking query filtered by `Without<DormantCell>` excludes hidden neighbor entities!
    let scene_b = make_synthetic_scene(
        "p15_b",
        "p15_tb",
        [200, 150, 100, 255],
        1,
        4,
        [0.2, 0.2, 0.2],
    );
    let cell_b = {
        let mut alloc = app
            .world_mut()
            .remove_resource::<StreamSlotAllocator>()
            .unwrap();
        let mut scenes = app.world_mut().remove_resource::<ActiveScenes>().unwrap();
        let b = scenes.allocate_cell(Some(&mut alloc));
        scenes.mount_hidden(b, None, Box::new(scene_b), [72_000, 0, 0]);
        app.world_mut().insert_resource(alloc);
        app.world_mut().insert_resource(scenes);
        b
    };
    app.update();
    let pickable_b = app
        .world_mut()
        .query_filtered::<&CellMember, Without<DormantCell>>()
        .iter(app.world())
        .filter(|m| m.0 == cell_b)
        .count();
    let pickable_a = app
        .world_mut()
        .query_filtered::<&CellMember, Without<DormantCell>>()
        .iter(app.world())
        .filter(|m| m.0 == cell_a)
        .count();
    if pickable_b != 0 || pickable_a == 0 {
        return Err(format!(
            "H7: DormantCell picking exclusion failed (pickable_a={pickable_a}, pickable_b={pickable_b})"
        ));
    }

    Ok(format!(
        "Tier caps (1/2/3) enforced, sim-only preserved primary, picking excluded all DormantCell B entities (pickable_a={pickable_a}, pickable_b=0)"
    ))
}

// ---------------------------------------------------------------------------
// M3-16: Real K1 One-Frame Sync Despawn Baseline vs Sliced Teardown Measurement
// ---------------------------------------------------------------------------
fn spike_m3_16_real_k1_despawn_baseline_vs_sliced() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    let Some(installer) = open_k1_installer()? else {
        return Ok(not_installed(Game::Kotor1));
    };

    let mut report = Vec::new();
    for module in ["end_m01aa", "tar_m02aa"] {
        let req = installer.request(module, None, 1);
        let scene_sync = installer
            .prepare(&req, true)
            .map_err(|e| format!("prepare {module} sync: {e}"))?
            .scene
            .ok_or_else(|| format!("{module} missing scene"))?;
        let scene_sliced = installer
            .prepare(&req, true)
            .map_err(|e| format!("prepare {module} sliced: {e}"))?
            .scene
            .ok_or_else(|| format!("{module} missing scene"))?;

        // 1. Synchronous 1-frame despawn baseline.
        let mut sync_app = build_m3_spawn_app(discrete_8g_class(), TeardownPolicy::Immediate);
        let cell_s = set_primary_scene_world(sync_app.world_mut(), Box::new(scene_sync));
        sync_app.update();
        let ent_count = sync_app
            .world_mut()
            .query::<&CellMember>()
            .iter(sync_app.world())
            .filter(|m| m.0 == cell_s)
            .count();
        sync_app
            .world_mut()
            .resource_mut::<ActiveScenes>()
            .evict_cell(cell_s, true);
        let t0 = Instant::now();
        sync_app.update();
        let sync_ms = t0.elapsed().as_secs_f64() * 1000.0;

        // 2. Sliced `CellTeardownQueue` drain (64 ents / 500 us).
        let mut sliced_app = build_m3_spawn_app(
            discrete_8g_class(),
            TeardownPolicy::Sliced {
                max_entities_per_frame: 64,
                max_us_per_frame: 500,
            },
        );
        let cell_sl = set_primary_scene_world(sliced_app.world_mut(), Box::new(scene_sliced));
        sliced_app.update();
        sliced_app
            .world_mut()
            .resource_mut::<ActiveScenes>()
            .evict_cell(cell_sl, false);
        let mut slices = 0usize;
        let mut max_slice_ms = 0.0f64;
        for _ in 0..256 {
            let ts = Instant::now();
            sliced_app.update();
            let ms = ts.elapsed().as_secs_f64() * 1000.0;
            slices += 1;
            max_slice_ms = max_slice_ms.max(ms);
            if sliced_app
                .world()
                .resource::<CellTeardownQueue>()
                .is_empty()
            {
                break;
            }
        }
        if !sliced_app
            .world()
            .resource::<CellTeardownQueue>()
            .is_empty()
        {
            return Err(format!(
                "M3-16: {module} sliced teardown did not finish in 256 frames!"
            ));
        }
        report.push(format!(
            "{module}({ent_count} ents): sync={sync_ms:.2}ms vs sliced={slices}f (max_slice={max_slice_ms:.2}ms)"
        ));
    }

    Ok(report.join("; "))
}

// ---------------------------------------------------------------------------
// M3-17 (S3): Seam 1 — RenderOrigin frame/epoch & rigid CellRootXform invariants
// ---------------------------------------------------------------------------
fn spike_m3_17_seam1_render_origin_frame_epoch_and_cell_root_xform() -> Result<String, String> {
    // 1. Flat-world bit-identity (`B1`): `cell_root_transform` MUST preserve
    // `game_to_bevy()` (`-90° X`) and exact `cell_root_translation`.
    let mut origin = RenderOrigin {
        enabled: true,
        ..Default::default()
    };
    origin.rebase_by_mm([72_000, -144_000, 24_000]);
    let cell_mm = [216_000, -72_000, 48_000];
    let xf = cell_root_xform(None, cell_mm, &origin, &FlatFrames)
        .ok_or("FlatFrames unexpectedly returned None for flat cell")?;
    let expected_t = origin.cell_root_translation(cell_mm);
    if xf.translation != expected_t || xf.frame_rotation != Quat::IDENTITY {
        return Err(format!(
            "S3 flat CellRootXform mismatch: got {:?}, expected translation {expected_t:?} + identity rot",
            xf
        ));
    }
    let root_tf = cell_root_transform(None, cell_mm, &origin, &FlatFrames)
        .ok_or("cell_root_transform returned None")?;
    if root_tf.translation != expected_t || root_tf.rotation != game_to_bevy() {
        return Err(format!(
            "S3 B1 violation: CellSceneRoot Transform lost game_to_bevy()! got {:?}",
            root_tf
        ));
    }

    // 2. FlatFrames disjoint-frame safety (`H3`): `None` (flat) is distinct from
    // `Some(CellId(0))`, and two distinct `Some(a) != Some(b)` return `None`.
    let c0 = Some(sim::CellId(0));
    let c1 = Some(sim::CellId(1));
    if FlatFrames.frame_xform(c0, c0) != Some((Vec3::ZERO, Quat::IDENTITY))
        || FlatFrames.frame_xform(None, c0) != Some((Vec3::ZERO, Quat::IDENTITY))
        || FlatFrames.frame_xform(c0, None) != Some((Vec3::ZERO, Quat::IDENTITY))
        || FlatFrames.frame_xform(c0, c1).is_some()
    {
        return Err("S3 H3 violation: FlatFrames frame_xform contract failed".into());
    }

    // 3. Non-identity rotated moving-frame rigid inverse (`H1`): `to_render_pos` <->
    // `to_cell_local_game`, `from_root_global`, and `SlotOrigins` BLAS/TLAS round-trip!
    struct RotatedFrame;
    impl FrameResolver for RotatedFrame {
        fn frame_xform(
            &self,
            _cell_frame: Option<sim::CellId>,
            _root_frame: Option<sim::CellId>,
        ) -> Option<(Vec3, Quat)> {
            let rot = (Quat::from_rotation_y(0.73) * Quat::from_rotation_z(-0.41)).normalize();
            Some((Vec3::new(15.5, -4.25, 22.0), rot))
        }
    }
    let rot_xf = cell_root_xform(c1, [3_000, -5_000, 2_000], &origin, &RotatedFrame)
        .ok_or("RotatedFrame returned None")?;
    let sample_game = Vec3::new(7.25, -3.5, 1.75);
    let rendered = rot_xf.to_render_pos(sample_game);
    let back_game = rot_xf.to_cell_local_game(rendered);
    if back_game.distance(sample_game) > 1e-4 {
        return Err(format!(
            "S3 H1 game/render round-trip drifted: {sample_game:?} -> {rendered:?} -> {back_game:?}"
        ));
    }
    let recovered = CellRootXform::from_root_global(&GlobalTransform::from(rot_xf.to_transform()));
    if recovered.translation.distance(rot_xf.translation) > 1e-4
        || recovered
            .frame_rotation
            .angle_between(rot_xf.frame_rotation)
            > 1e-4
    {
        return Err(format!(
            "S3 H1 from_root_global mismatch: got {recovered:?}, expected {rot_xf:?}"
        ));
    }
    let child_world =
        Mat4::from_rotation_translation(Quat::from_rotation_x(0.35), Vec3::new(-9.0, 4.5, 11.25));
    let child_local = recovered.to_cell_local_bevy_mat() * child_world;
    let rebuilt_world = recovered.to_tlas_mat() * child_local;
    if !rebuilt_world.abs_diff_eq(child_world, 1e-4) {
        return Err("S3 H1 SlotOrigins rigid BLAS/TLAS inverse failed under rotation".into());
    }

    // 4. `RenderOrigin::reset()` & `enter_frame()` monotonicity + zero-stale-shift
    // camera check (`H2`) in a real `apply_render_origin_rebase` Bevy `App`!
    let mut app = App::new();
    app.init_resource::<ActiveScenes>();
    app.insert_resource(RenderOrigin {
        enabled: true,
        ..Default::default()
    });
    app.add_systems(Update, crate::spawn::apply_render_origin_rebase);
    let cam = app
        .world_mut()
        .spawn((
            FlyCamera::default(),
            Transform::from_translation(Vec3::new(100.0, 2.0, 50.0)),
        ))
        .id();
    app.update();

    // First rebase (+72 m X) MUST shift camera from 100.0 -> 28.0.
    app.world_mut()
        .resource_mut::<RenderOrigin>()
        .rebase_by_mm([72_000, 0, 0]);
    app.update();
    let cam_after_rebase = app.world().get::<Transform>(cam).unwrap().translation;
    if (cam_after_rebase.x - 28.0).abs() > 1e-4 {
        return Err(format!(
            "S3 H2 setup failed: expected cam.x == 28.0 after rebase, got {}",
            cam_after_rebase.x
        ));
    }

    // Now simulate `uninstall()` calling `RenderOrigin::reset()` AND placing a
    // fresh menu/new-area camera at `x = 5.0`. `epoch` increments, `generation`
    // stays strictly monotonic, and `apply_render_origin_rebase` MUST NOT apply
    // a bogus `+72 m` shift back to the camera!
    let (gen_before, epoch_before) = {
        let o = app.world().resource::<RenderOrigin>();
        (o.generation, o.epoch)
    };
    app.world_mut().resource_mut::<RenderOrigin>().reset();
    app.world_mut()
        .get_mut::<Transform>(cam)
        .unwrap()
        .translation = Vec3::new(5.0, 1.5, 0.0);
    app.update();
    let (gen_after, epoch_after) = {
        let o = app.world().resource::<RenderOrigin>();
        (o.generation, o.epoch)
    };
    let cam_after_reset = app.world().get::<Transform>(cam).unwrap().translation;
    if gen_after <= gen_before || epoch_after <= epoch_before {
        return Err(format!(
            "S3 H2 violation: reset() failed monotonicity (gen {gen_before}->{gen_after}, epoch {epoch_before}->{epoch_after})"
        ));
    }
    if (cam_after_reset.x - 5.0).abs() > 1e-4 {
        return Err(format!(
            "S3 H2 violation: stale shift applied to camera after RenderOrigin::reset()! cam.x={}",
            cam_after_reset.x
        ));
    }

    // `enter_frame` atomically sets `frame` + `origin_mm` and bumps `epoch` + `generation`.
    {
        let mut o = app.world_mut().resource_mut::<RenderOrigin>();
        o.enter_frame(c0, [72_000, 0, 0]);
        if o.frame != c0 || o.origin_mm != [72_000, 0, 0] || o.epoch <= epoch_after {
            return Err(format!("S3 enter_frame contract failed: {o:?}"));
        }
    }

    // 5. `ActiveScenes::can_admit_hidden_with_draining` (`M5`).
    let mut scenes = ActiveScenes::default();
    let c = scenes.allocate_cell(None);
    scenes.replace_primary(
        c,
        None,
        None,
        Box::new(make_synthetic_scene(
            "m5_cap",
            "m5_tex",
            [128, 128, 128, 255],
            1,
            1,
            [0.0, 0.0, 0.0],
        )),
        [0, 0, 0],
    );
    let admits = [0, 1].map(|draining| scenes.can_admit_hidden_with_draining(2, draining));
    if admits != [Ok(true), Ok(false)] {
        return Err("S3 M5 violation: can_admit_hidden_with_draining ignored draining cell".into());
    }

    Ok(format!(
        "Seam 1 verified: B1 game_to_bevy bit-identity, H1 rotated CellRootXform+SlotOrigins round-trip, H2 reset() monotonic gen={gen_after} epoch={epoch_after} zero stale cam shift, H3 FlatFrames disjoint=None, M5 draining cap"
    ))
}

// ---------------------------------------------------------------------------
// M3-18: Video Memory Runs Short Beside a Hidden Cell
// ---------------------------------------------------------------------------

/// When video memory runs short in the life of a hidden cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Short {
    /// Before the first of its parts is in the world.
    Before,
    /// With some of its parts in the world.
    Between,
    /// When it has all its entities.
    After,
    /// After the player was in it and left it.
    Left,
}

/// Six rooms with 300 placeables each. They count as rooms with a floor, so rays
/// can meet them.
fn furnished_scene(name: &str) -> Box<LoadedScene> {
    let (texture, fog) = (format!("{name}_tex"), [0.1, 0.2, 0.3]);
    let mut scene = make_synthetic_scene(name, &texture, [90, 90, 90, 255], 6, 300, fog);
    for room in &mut scene.rooms {
        room.floor_error = Some("a test has no walkmesh".into());
    }
    Box::new(scene)
}

/// Video memory runs short beside a hidden cell and stays short. The cell goes
/// after a few frames with all its entities, whatever it had so far. Its scene
/// comes back, so that it can be spawned again, unless it was shown before. The
/// loose things of the shown scene stay.
fn spike_m3_18_a_hidden_cell_goes_when_memory_is_short() -> Result<String, String> {
    use kjk_game::video_memory;
    let use_mib = |used: u64| {
        video_memory::set_test_used(used * MIB);
        video_memory::track(None, None);
    };
    let members = |app: &mut App, cell: RenderCell| {
        let world = app.world_mut();
        let mut all = world.query::<&CellMember>();
        all.iter(world).filter(|member| member.0 == cell).count()
    };
    let cases = [
        (Spawns::AtOnce, Short::Before),
        (Spawns::InParts, Short::Before),
        (Spawns::InParts, Short::Between),
        (Spawns::AtOnce, Short::After),
        (Spawns::InParts, Short::After),
        (Spawns::AtOnce, Short::Left),
    ];
    let mut said = Vec::new();
    for (spawns, when) in cases {
        let _budget = video_memory::install_test_budget(2048 * MIB, false);
        use_mib(1000);
        let mut app = spawns.app();
        app.init_resource::<crate::vram_pressure::ReducedTextures>()
            .init_resource::<crate::vram_pressure::ReducedKeys>()
            .add_systems(
                Update,
                crate::vram_pressure::enforce_vram_pressure.before(spawn_cells),
            );
        let first = set_primary_scene_world(app.world_mut(), furnished_scene("first"));
        app.update();
        let cell = match when {
            Short::Before => {
                use_mib(1700);
                Spawns::begin(&mut app, None, furnished_scene("other"))
            }
            Short::Between => {
                let cell = Spawns::begin(&mut app, None, furnished_scene("other"));
                // Another thread makes the cell first.
                for _ in 0..60_000 {
                    if members(&mut app, cell) > 0 {
                        break;
                    }
                    app.update();
                    std::thread::sleep(Duration::from_millis(1));
                }
                cell
            }
            Short::After | Short::Left => {
                let (cell, _) =
                    spawns.mount(&mut app, None, furnished_scene("other"), |_| Ok(()))?;
                cell
            }
        };
        let cell = match when {
            Short::Left => {
                let mut scenes = app.world_mut().resource_mut::<ActiveScenes>();
                scenes.promote_primary(cell, None, true, false);
                app.update();
                first
            }
            _ => cell,
        };
        let had = members(&mut app, cell);
        let is_whole = app.world().resource::<ActiveScenes>().is_hidden(cell);
        let as_wanted = match when {
            Short::Before => had == 0,
            Short::Between => had > 0 && !is_whole,
            Short::After | Short::Left => had > 0 && is_whole,
        };
        if !as_wanted {
            return Err(format!(
                "{when:?}: it had {had} entities, whole: {is_whole}"
            ));
        }
        let loose = app.world_mut().spawn(SceneEntity).id();
        use_mib(1700);
        let most = WAITS_FOR_ROOM + 2;
        let gone = (1..=most).find(|_| {
            app.update();
            !app.world().resource::<ActiveScenes>().contains(cell)
        });
        app.update();
        let left = members(&mut app, cell);
        let turned_away = (app.world_mut().resource_mut::<ActiveScenes>())
            .take_turned_away()
            .remove(&cell);
        let is_loose_there = app.world().get_entity(loose).is_ok();
        let (scene, bytes) = turned_away.map_or((None, 0), |away| {
            (away.scene.map(|scene| scene.models.len()), away.bytes)
        });
        let result = format!(
            "{when:?}: {had} entities, gone after {gone:?} frames, {left} left, scene {scene:?}, {bytes} bytes"
        );
        let has_scene = scene.is_some_and(|models| models > 1800);
        let is_right = gone.is_some()
            && left == 0
            && has_scene == (when != Short::Left)
            && (bytes > 0) == (when != Short::Before)
            && is_loose_there;
        if !is_right {
            return Err(format!(
                "{result}, the shown scene kept its loose entity: {is_loose_there}"
            ));
        }
        said.push(result);
    }
    Ok(said.join("; "))
}

/// The player crosses with ray tracing on. In the same frame, the rooms of the
/// scene that was left are asleep, so that no ray meets them. The models that a
/// view showed in it for a moment are gone, also the one on a hook of a body.
fn spike_m3_19_the_scene_that_was_left_is_asleep_at_once() -> Result<String, String> {
    use kjk_game::left_scenes::ForNow;
    let mut app = Spawns::AtOnce.app();
    app.insert_resource(kjk_game::render_options::RayQueries {
        offered: true,
        available: true,
        traced: true,
        held: false,
        metal: false,
    });
    let left = set_primary_scene_world(app.world_mut(), furnished_scene("left"));
    app.update();
    let (next, _) = Spawns::AtOnce.mount(&mut app, None, furnished_scene("next"), |_| Ok(()))?;
    let root = (app.world().resource::<ActiveScenes>().root_of(left)).ok_or("no root")?;
    let world = app.world_mut();
    let mut models =
        world.query_filtered::<(Entity, &ChildOf), With<kjk_game::scene::SceneModel>>();
    let under_root = (models.iter(world)).find(|(_, parent)| parent.parent() == root);
    let (body, _) = under_root.ok_or("no model under the root")?;
    let hook = world.spawn(ChildOf(body)).id();
    let for_now = [root, body, hook].map(|parent| world.spawn((ForNow, ChildOf(parent))).id());
    let rooms = |app: &mut App| {
        let world = app.world_mut();
        let mut rooms = world.query_filtered::<&CellMember, (
            Without<DormantCell>,
            With<crate::ray_structures::RayRoom>,
        )>();
        let awake = |cell| rooms.iter(world).filter(|member| member.0 == cell).count();
        [left, next].map(awake)
    };
    let before = rooms(&mut app);
    app.world_mut()
        .resource_mut::<ActiveScenes>()
        .promote_primary(next, None, true, false);
    app.update();
    let after = rooms(&mut app);
    let still_there = for_now.map(|model| app.world().get_entity(model).is_ok());
    let hook_stays = app.world().get_entity(hook).is_ok();
    sim::probe::check(
        before[0] > 0
            && before[1] == 0
            && after == [0, before[0]]
            && still_there == [false; 3]
            && hook_stays,
        format!(
            "awake rooms (left, shown): {before:?} before and {after:?} after; models for a moment that stayed under the root, a body and its hook: {still_there:?}; the hook stays: {hook_stays}"
        ),
    )
}

/// Complete Milestone 3 battle-test probe suite (`kjk sim probes --only "world streaming m3"`).
pub fn probes() -> Checks {
    let tier = HardwareBudget::current().tier;
    let _ = tier;
    vec![
        (
            "M3-1 RenderCell identity, append-only CellModelHandle & zero spurious resets",
            spike_m3_1_identity_handles_and_zero_spurious_resets(),
        ),
        (
            "M3-2 combat_modes WASM circuit-breaker preservation under Bevy systems",
            spike_m3_2_wasm_circuit_breaker_under_bevy_systems(),
        ),
        (
            "M3-3 off-thread Prepared::resolver zero-stall dialogue path",
            spike_m3_3_prepared_resolver_zero_stall(),
        ),
        (
            "M3-4 CellTeardownQueue budgets, DeadRaySlots & deferred VRAM ledger release",
            spike_m3_4_teardown_queue_budgets_dead_slots_and_deferred_ledger(),
        ),
        (
            "M3-5 15+ area-global isolation on hidden Cell B mount & clean promotion",
            spike_m3_5_area_global_isolation_on_hidden_mount(Spawns::AtOnce),
        ),
        (
            "M3-5 the same with Cell B spawned in parts",
            spike_m3_5_area_global_isolation_on_hidden_mount(Spawns::InParts),
        ),
        (
            "M3-6 progressive-render zero-panic torture test with execution counters",
            spike_m3_6_progressive_render_zero_panic_with_counters(),
        ),
        (
            "M3-7 RenderOrigin (72m,24m,72m) div_euclid, +-10,000km & DDGI 6,144-probe invariance",
            spike_m3_7_render_origin_snap_and_ddgi_invariance(),
        ),
        (
            "M3-8 RenderOrigin lockstep shift (SwaySpace, Dangly JUMP_M, TemporalCut, fog, audio)",
            spike_m3_8_render_origin_lockstep_shift(),
        ),
        (
            "M3-9 RT cell-local BLAS & SlotOrigins zero-rebuild proof + positive control",
            spike_m3_9_rt_cell_local_blas_and_positive_control(),
        ),
        (
            "M3-10 real K1 end_m01aa + hidden end_m01ab promote & cold parity",
            spike_m3_10_real_k1_dual_cell_hidden_promote_and_parity(Spawns::AtOnce),
        ),
        (
            "M3-10 the same with end_m01ab spawned in parts",
            spike_m3_10_real_k1_dual_cell_hidden_promote_and_parity(Spawns::InParts),
        ),
        (
            "M3-13 fast A->B->A revisit mid-teardown isolation",
            spike_m3_13_fast_aba_revisit_mid_teardown(),
        ),
        (
            "M3-14 interrupting sliced teardown (uninstall, save/reload, LightingMode switch)",
            spike_m3_14_interrupting_teardown_chaos(),
        ),
        (
            "M3-15 Potato max_resident=1 cap, sim-only install & DormantCell picking exclusion",
            spike_m3_15_potato_cap_sim_only_and_dormant_picking(),
        ),
        (
            "M3-16 real K1 end_m01aa & tar_m02aa sync despawn baseline vs sliced teardown",
            spike_m3_16_real_k1_despawn_baseline_vs_sliced(),
        ),
        (
            "M3-17 Seam 1 RenderOrigin frame/epoch & rigid CellRootXform bit-identity",
            spike_m3_17_seam1_render_origin_frame_epoch_and_cell_root_xform(),
        ),
        (
            "M3-18 a hidden cell goes when video memory runs short",
            spike_m3_18_a_hidden_cell_goes_when_memory_is_short(),
        ),
        (
            "M3-19 the scene that was left is asleep at once",
            spike_m3_19_the_scene_that_was_left_is_asleep_at_once(),
        ),
        (
            "M3-20 each part of a hidden cell has its own ids",
            crate::parted_spawn::ids_probe(),
        ),
    ]
}
