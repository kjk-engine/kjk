//! Spawns what a run draws: nothing, one model, or a module's rooms. It
//! turns the scene's models into Bevy meshes with their materials and
//! lights, picks the lights each frame, and draws the blades. The scene's
//! camera is `scene_camera`'s. The scene's shared vocabulary (its
//! resources, markers, camera bundles and the conversion from the game's
//! space) is `scene`'s.
//!
//! Everything stays in the game's space (Z up) under one root turned into
//! Bevy's (Y up).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
use bevy::light::cluster::{ClusterConfig, GlobalClusterSettings};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::extract_resource::ExtractResourcePlugin;
use bevy::render::renderer::{RenderAdapterInfo, RenderDevice};
use bevy::render::storage::ShaderBuffer;
use bevy::render::view::{
    NoIndirectDrawing, ResolveCompositingSpaces, ResolvedCompositingSpace, prepare_view_targets,
};
use bevy::render::{Render, RenderApp, RenderSystems};
use console::{AnimationTime, DumpFacts};

use crate::material::{self, OdysseyMaterial, OdysseyMaterialPlugin};
use crate::parted_spawn::SpawnJobs;
use crate::quad_list::{QuadList, Quads};
use crate::shadow_tiles::Drawn;
use kjk_game::asset_shelf::Shelf;
use kjk_game::left_scenes::{ForNow, Left};
use kjk_game::lights::{AreaLight, GpuLight, LightList, Lighting, MAX_LIGHTS};
use kjk_game::material_maps::SurfaceKind;
use kjk_game::scene::{
    ActiveScenes, AreaFogColor, BLOCKS_ON_GPU, BladeLights, BladesDrawn, BodyLights, CarriedLights,
    CellAdded, CellAreaData, CellMember, CellRemoved, CellRenderState, CellRootXform,
    CellSceneRoot, ControlledAt, ControlledRoom, Culling, DormantCell, DrawnBlades, EncodedView,
    FlyCamera, LightsPicked, LiveBlade, LiveBlades, PrimaryCellChanged, PrimaryScene,
    PrimarySceneRev, RenderCell, RenderOrigin, RetiredBlades, RoomOf, RoomsCulled, SceneEntity,
    SceneLights, SceneModel, SceneRoot, SceneSpawn, SharedImages, TEXTURE_SIDE, TeardownPolicy,
    VariantImages, add_cut_culling, animate, animation_seconds, animator, blade_mesh,
    cell_root_xform, cull_rooms, fill_variant, find_controlled, first_pose, flipbook_images, fly,
    game_to_bevy, local_bounds, local_triangles, material_image, material_image_named,
    minimized_frame, odyssey_mesh, placement, primary_scene_changed, reserve_variant, room_at,
    to_game_world, to_mat4, within,
};
use kjk_game::surface::Surface;
use kjk_game::viewer::{LoadedScene, Placed};

/// The tag a mesh of room `room` carries. It is the room's index plus 1,
/// so a mesh with no tag (0) is in no room (`odyssey_light_list.wesl` `mesh_room`).
fn room_tag(room: usize) -> bevy::mesh::MeshTag {
    bevy::mesh::MeshTag::new(room as u32 + 1)
}

/// The `MeshTag` of a mesh of model `model`, a character's or a
/// placeable's: the model with `shadows::OWNER_TAG` set. Its own capsules
/// or box cast no shadow on it (`odyssey_shadows.wesl`'s `near_casters`).
fn owner_tag(model: usize) -> bevy::mesh::MeshTag {
    bevy::mesh::MeshTag::new(kjk_game::shadows::OWNER_TAG | model as u32)
}

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        kjk_game::teardown::add(app, kjk_game::teardown::Step::Warmup, crate::warmup::abort);
        kjk_game::teardown::add(app, kjk_game::teardown::Step::Scene, uninstall);
        app.add_plugins((
            crate::mesh_shapes::MeshShapesPlugin,
            crate::warmup::WarmupPlugin,
            kjk_game::room_queries::RoomQueriesPlugin,
        ))
        .add_observer(lean_camera)
        .add_systems(
            PostUpdate,
            follow_resized_images.before(bevy::camera::CameraUpdateSystems),
        )
        .add_systems(
            PostUpdate,
            minimized_frame.after(bevy::camera::CameraUpdateSystems),
        );
        // A camera drawing over the world (`over_world`) starts from the
        // target as the cameras before it left it, their post passes (the
        // video grade) included: without the writeback its MSAA samples
        // still hold the world as drawn, and resolving them over the frame
        // undid every pass between whenever it drew anything.
        app.add_plugins(bevy_post_process::msaa_writeback::MsaaWritebackPlugin);
        app.add_plugins(crate::sky_box::SkyBoxPlugin);
        app.add_plugins((
            ExtractComponentPlugin::<EncodedView>::default(),
            ExtractResourcePlugin::<RenderOrigin>::default(),
        ));
        app.add_message::<CellAdded>()
            .add_message::<CellRemoved>()
            .add_message::<PrimaryCellChanged>();
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(
                Render,
                (
                    keep_encoded_views
                        .in_set(RenderSystems::CreateViews)
                        .after(ResolveCompositingSpaces)
                        .before(prepare_view_targets),
                    crate::vram_pressure::reextract_late_meshes
                        .in_set(RenderSystems::PrepareMeshes)
                        .after(bevy::pbr::collect_meshes_for_gpu_building),
                ),
            );
        }
        app.add_plugins(kjk_game::visual_settings::VisualSettingsPlugin)
            .add_plugins(kjk_game::shader_checks::ShaderDiskPlugin)
            .add_plugins((
                (
                    OdysseyMaterialPlugin,
                    crate::gui_scene_view::GuiSceneViewPlugin,
                ),
                crate::shell::ShellPlugin,
                kjk_game::heat_haze::HeatHazePlugin,
                kjk_game::speed_blur::SpeedBlurPlugin,
                kjk_game::temporal::TemporalPlugin,
                kjk_game::rolloff::RollOffPlugin,
                crate::own_fx::OwnFxPlugin,
                kjk_game::face_rig::FaceRigPlugin,
                kjk_game::settled::SettledPlugin,
                kjk_game::dangly::DanglyPlugin,
                kjk_game::wind::WindPlugin,
                crate::weather::WeatherPlugin,
                kjk_game::shadows::ShadowsPlugin,
                crate::shadow_tiles::ShadowTilesPlugin,
                (
                    crate::body_levels::BodyLevelsPlugin,
                    crate::weapon_levels::WeaponLevelsPlugin,
                    crate::hair_show::HairShowPlugin,
                    crate::soft_movement::SoftMovementPlugin,
                    crate::helper_joints::HelperJointsPlugin,
                    kjk_game::arms_out::ArmsOutPlugin,
                ),
            ))
            .add_plugins((
                kjk_game::light_probes::LightProbesPlugin,
                crate::saber_capsule::SaberCapsulePlugin,
                crate::ray_structures::RayStructuresPlugin,
                crate::effects_quality::EffectsQualityPlugin,
                kjk_game::ambient_occlusion::AmbientOcclusionPlugin,
                kjk_game::prepasses::PrepassesPlugin,
                crate::legacy_blend::LegacyBlendPlugin,
                crate::ssr::SsrPlugin,
                crate::volumetrics::VolumetricsPlugin,
                kjk_game::exposure::ExposurePlugin,
                crate::rt_gi::RtGiPlugin,
                crate::rt_direct::RtDirectPlugin,
                kjk_game::fixed_bounds::FixedBoundsPlugin,
                (
                    kjk_game::loose_view::LooseViewPlugin::<OdysseyMaterial>::default(),
                    crate::loose_sim::LooseSimPlugin,
                ),
                crate::entity_cull::EntityCullPlugin,
            ))
            .add_plugins((
                kjk_game::detail_normals::DetailNormalsPlugin,
                crate::shadow_rays::ShadowRaysPlugin,
                kjk_game::surroundings::SurroundingsPlugin,
            ))
            .add_plugins(crate::atmosphere::WeatherAndFogPlugin)
            .add_systems(Startup, kjk_game::scene_camera::spawn_camera)
            .add_systems(Update, kjk_game::walk::step)
            .add_systems(
                Update,
                // Pin-Before-Release: `spawn_cells` mounts arriving cells first so
                // shared textures hit `AssetTexturePool`'s live table, `activate_area`
                // updates area-wide globals ONLY when primary changes, then
                // `tick_cell_teardown_queue` drains departing cells (immediately for
                // loading-screen swaps, sliced for seamless background evictions).
                (
                    crate::vram_pressure::enforce_vram_pressure,
                    apply_render_origin_rebase,
                    mark_hidden,
                    (crate::parted_spawn::place_parts, spawn_cells, activate_area)
                        .chain()
                        .in_set(SceneSpawn),
                    crate::cell_streamer::tick_cell_teardown_queue,
                    crate::vram_pressure::promote_reduced,
                    crate::vram_pressure::rebind_replaced,
                    crate::vram_pressure::rebind_material::<OdysseyMaterial>,
                    crate::vram_pressure::rebind_material::<crate::shell::ShellMaterial>,
                    crate::warmup::start
                        .in_set(kjk_game::pipelines::WarmupStart)
                        .run_if(primary_scene_changed),
                    forget_scene_textures.in_set(kjk_game::pipelines::WarmupStart),
                )
                    .chain()
                    .before(kjk_game::scene_camera::apply_camera_request),
            )
            .init_resource::<ActiveScenes>()
            .init_resource::<SpawnJobs>()
            .init_resource::<PrimarySceneRev>()
            .init_resource::<RenderOrigin>()
            .init_resource::<ActiveWaterSdfParams>()
            .init_resource::<TeardownPolicy>()
            .init_resource::<crate::vram_pressure::ReducedTextures>()
            .init_resource::<crate::vram_pressure::ReducedKeys>()
            .init_resource::<crate::vram_pressure::ReplacedImages>()
            .init_resource::<Culling>()
            .init_resource::<SceneTextures>()
            .init_resource::<BakedLightMeshes>()
            .init_resource::<ControlledRoom>()
            .init_resource::<ControlledAt>()
            .init_resource::<SceneLights>()
            .init_resource::<CarriedLights>()
            .init_resource::<kjk_game::blaster_view::ShotLights>()
            .init_resource::<BladeLights>()
            .init_resource::<AnimatedMaterials>()
            .init_resource::<LiveBlades>()
            .init_resource::<DrawnBlades>()
            .init_resource::<RetiredBlades>();
        init_streaming_resources(app);
        app.add_systems(
            Update,
            (
                crate::cell_streamer::watch_modified_images,
                crate::cell_streamer::tick_cell_upload_queue,
            )
                .chain()
                .after(kjk_game::pipelines::WarmupStart),
        )
        .add_systems(
            Update,
            (
                kjk_game::loose_view::orbit,
                kjk_game::scene_camera::apply_camera_request,
                fly,
                find_controlled,
                cull_rooms.in_set(RoomsCulled).before(console::ConsoleQueue),
                pick_lights
                    .in_set(LightsPicked)
                    .before(console::ConsoleQueue),
                scroll_uvs,
                cycle_flipbooks,
                animate,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            // Before the meshes' changes are sent on: drawn after it,
            // a blade would show where its hilt was a frame earlier, and
            // material mode changes must touch materials before asset extraction.
            (
                sync_lighting_mode_materials,
                build_cutouts,
                (retire_blades, draw_blades).chain().in_set(BladesDrawn),
                update_tile_lights,
            )
                .after(bevy::transform::TransformSystems::Propagate)
                .before(bevy::asset::AssetEventSystems),
        )
        .add_systems(
            Update,
            (show_during, follow_paths).before(bevy::transform::TransformSystems::Propagate),
        );
        add_first_pose(app);
        add_cut_culling(app);
    }

    fn finish(&self, app: &mut App) {
        let blocks = app
            .world()
            .get_resource::<CompressedImageFormatSupport>()
            .is_some_and(|support| support.0.contains(CompressedImageFormats::BC));
        BLOCKS_ON_GPU.store(blocks, Ordering::Relaxed);
        let mut max_side = TEXTURE_SIDE.load(Ordering::Relaxed);
        if let Some(device) = app.world().get_resource::<RenderDevice>() {
            max_side = device.limits().max_texture_dimension_2d;
            TEXTURE_SIDE.store(max_side, Ordering::Relaxed);
        }
        let adapter_info = app
            .world()
            .get_resource::<RenderAdapterInfo>()
            .cloned()
            .or_else(|| {
                app.get_sub_app(RenderApp)
                    .and_then(|render| render.world().get_resource::<RenderAdapterInfo>().cloned())
            });
        let gpu_class = kjk_game::hardware_budget::GpuStreamingClass::detect(
            adapter_info.as_ref(),
            app.world().get_resource::<RenderDevice>(),
            blocks,
            max_side,
        );
        app.world_mut().insert_resource(gpu_class);
        // On a card with little memory, a mesh buffer grows to at most
        // 64 MiB, and a mesh of over 32 MiB gets a buffer of its own. With
        // Bevy's 512 MiB, a growing buffer needed the old and the new buffer
        // at once, up to 1.3 GiB in one piece.
        if gpu_class.low_vram
            && let Some(mut settings) = app.get_sub_app_mut(RenderApp).and_then(|render| {
                render
                    .world_mut()
                    .get_resource_mut::<bevy::render::mesh::allocator::MeshAllocatorSettings>()
            })
        {
            settings.slab_allocator_settings.max_slab_size = 64 << 20;
            settings.slab_allocator_settings.large_threshold = 32 << 20;
        }
        if !blocks {
            info!("no BC texture formats on this GPU: DXT textures are decoded to RGBA8");
        }
        // Bevy's light clustering is off: no material reads the clusters
        // (the Odyssey material reads the lights' list by index, filled
        // either way), and clustering each camera's view every frame, on
        // the GPU, cost the render app 2.5 ms a frame. On the CPU, with no
        // clusters (`lean_camera`), it costs nothing.
        if let Some(mut settings) = app.world_mut().get_resource_mut::<GlobalClusterSettings>() {
            settings.gpu_clustering = None;
        }
    }
}

/// A model spawned after `animate` ran is posed by its clip before it is
/// first drawn (`first_pose`). That happens before the transforms are
/// propagated, and before the play view poses its creatures, so a creature
/// stands as the play view poses it, as before. The system's commands wait
/// for the end of the schedule, so it adds no point where other systems'
/// commands are applied.
pub(crate) fn add_first_pose(app: &mut App) {
    app.add_systems(
        PostUpdate,
        first_pose
            .before_ignore_deferred(bevy::transform::TransformSystems::Propagate)
            .before_ignore_deferred(kjk_game::dismemberment::CutsUndone)
            .before_ignore_deferred(kjk_game::play_view::Drawn),
    );
}

/// The hub's part of the scene's teardown on return to the menu
/// (`kjk_game::teardown::Step::Scene`), after the game's own
/// (`kjk_game::scene::uninstall`): the animated materials, the fitted volume
/// lights, the fitted lights' grid and the main material's animation.
pub(crate) fn uninstall(world: &mut World) {
    crate::cell_streamer::abort_on_uninstall(world);
    if let Some(mut r) = world.get_resource_mut::<AnimatedMaterials>() {
        *r = AnimatedMaterials::default();
    }
    if let Some(mut r) = world.get_resource_mut::<SceneTextures>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::volumetrics::FittedVolumeLights>() {
        *r = Default::default();
    }
    if kjk_game::light_mode::note_grid(false)
        && let Some(mut buffers) = world.get_resource_mut::<Assets<ShaderBuffer>>()
    {
        crate::fitted_lights::clear_grid(&mut buffers);
    }
    if let Some(mut r) = world.get_resource_mut::<crate::material::Animated>() {
        *r = Default::default();
    }
}

/// `(diffuse, lightmap, surface, env map, and the rest)`: one material each.
/// Includes any Classic override surface when binary-alpha promotion changes
/// `OpaqueAlpha -> Cutout` only under Enhanced, plus `whole` when keyed to 1.
type MaterialKey<'a> = (
    Option<&'a str>,
    Option<&'a str>,
    Surface,
    Option<Surface>,
    Option<&'a str>,
    [u32; 11],
    Option<[u32; 2]>,
    bool,
    Option<Surface>,
);

/// Material that swaps between Classic and Enhanced variants in place when
/// `LightingMode` changes (opaque vs bump water, binary-promoted cutouts, or
/// 0.35 coverage-rescaled cutout mip chains). Inactive GPU texture handles are
/// cleared to `None` and rebuilt lazily on switch to avoid doubled cutout VRAM.
#[derive(Clone)]
struct ModeSwapped {
    cell: RenderCell,
    id: AssetId<OdysseyMaterial>,
    classic: OdysseyMaterial,
    enhanced: OdysseyMaterial,
    classic_flipbook: Option<(Vec<Handle<Image>>, f32)>,
    enhanced_flipbook: Option<(Vec<Handle<Image>>, f32)>,
    /// When `Some`, Enhanced mode uses the coverage-rescaled `(name, 1)` image
    /// variant while Classic uses `(name, 0)`. Stores optional fallback stock IR
    /// if the texture is not present in `ActiveScenes`.
    rescaled_diffuse: Option<(String, Option<Arc<TextureIr>>)>,
    /// It is water whose Classic and Enhanced looks differ.
    water: bool,
}

/// One animated flip-book entry owned by a [`RenderCell`].
type FlipbookEntry = (
    RenderCell,
    AssetId<OdysseyMaterial>,
    Vec<Handle<Image>>,
    f32,
);

/// The scrolling materials, flip-books and mode-swapped materials that a
/// spawner met.
struct Moving {
    scrolling: Vec<(Handle<OdysseyMaterial>, Vec2)>,
    flipbooks: Vec<(Handle<OdysseyMaterial>, Vec<Handle<Image>>, f32)>,
    mode_swapped: Vec<ModeSwapped>,
}

#[derive(Resource, Default)]
pub(crate) struct AnimatedMaterials {
    /// Diffuse UVs that scroll, tagged by owning [`RenderCell`].
    scrolling: Vec<(RenderCell, AssetId<OdysseyMaterial>, Vec2)>,
    /// Flip-books: owning [`RenderCell`], each frame's image, and frames per second.
    flipbooks: Vec<FlipbookEntry>,
    /// Materials rebuilt/swapped in place on lighting mode change.
    mode_swapped: Vec<ModeSwapped>,
}

impl AnimatedMaterials {
    /// Whether any resident area has water that Modern Water draws.
    pub(crate) fn has_modern_water(&self) -> bool {
        self.mode_swapped.iter().any(|swapped| swapped.water)
    }

    /// Takes over the scrolling materials and flip-books `spawner` met under
    /// `spawner.render_cell`.
    pub fn adopt(&mut self, spawner: &mut Spawner) {
        self.adopt_for_cell(spawner.render_cell, spawner.take_moving());
    }

    /// Takes over the scrolling materials, flip-books, and mode-swapped
    /// materials of `moving`, tagging every entry with `cell`.
    fn adopt_for_cell(&mut self, cell: RenderCell, moving: Moving) {
        let scrolling = moving.scrolling.into_iter();
        self.scrolling
            .extend(scrolling.map(|(handle, dir)| (cell, handle.id(), dir)));
        let flipbooks = moving.flipbooks.into_iter();
        self.flipbooks
            .extend(flipbooks.map(|(handle, frames, fps)| (cell, handle.id(), frames, fps)));
        let mode_swapped = moving.mode_swapped.into_iter();
        self.mode_swapped.extend(mode_swapped.map(|mut entry| {
            entry.cell = cell;
            entry
        }));
    }

    /// Eagerly removes every animated and mode-swapped entry owned by `cell`
    /// on Frame 0 of teardown (`H4`, `M10`), preventing stale handles and
    /// protecting mid-teardown `LightingMode` switches.
    pub fn prune_cell(&mut self, cell: RenderCell) {
        self.scrolling.retain(|(c, ..)| *c != cell);
        self.flipbooks.retain(|(c, ..)| *c != cell);
        self.mode_swapped.retain(|entry| entry.cell != cell);
    }

    #[cfg(feature = "probes")]
    pub(crate) fn cell_counts(&self, cell: RenderCell) -> (usize, usize) {
        let anim = self.scrolling.iter().filter(|(c, ..)| *c == cell).count()
            + self.flipbooks.iter().filter(|(c, ..)| *c == cell).count();
        let swapped = self.mode_swapped.iter().filter(|e| e.cell == cell).count();
        (anim, swapped)
    }

    #[cfg(feature = "probes")]
    pub(crate) fn push_dummy_mode_swapped(&mut self, cell: RenderCell, count: usize) {
        let lighting = kjk_game::lights::Lighting {
            self_illum: [0.0; 3],
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            alpha: 1.0,
            is_static: false,
            is_room: false,
            room_flat: false,
            fogged: false,
        };
        let area = kjk_game::lights::AreaLight::ambient([1.0; 3]);
        for _ in 0..count {
            let mat = OdysseyMaterial::new(
                Vec4::ONE,
                None,
                None,
                None,
                kjk_game::surface::Surface::Opaque,
                &lighting,
                &area,
            );
            self.mode_swapped.push(ModeSwapped {
                cell,
                id: AssetId::default(),
                classic: mat.clone(),
                enhanced: mat,
                classic_flipbook: None,
                enhanced_flipbook: None,
                rescaled_diffuse: None,
                water: false,
            });
        }
    }

    /// `copy` of material `from` (a model's own, its clips keying it:
    /// `model_fx::own_materials`) scrolls and flips as `from` does.
    pub fn copied(&mut self, from: &Handle<OdysseyMaterial>, copy: &Handle<OdysseyMaterial>) {
        let scrolls = self.scrolling.iter().find(|(_, id, _)| *id == from.id());
        if let Some(&(cell, _, dir)) = scrolls {
            self.scrolling.push((cell, copy.id(), dir));
        }
        let flips = self.flipbooks.iter().find(|(_, id, ..)| *id == from.id());
        if let Some((cell, _, frames, fps)) = flips.cloned() {
            self.flipbooks.push((cell, copy.id(), frames, fps));
        }
        // The copy takes no `mode_swapped` entry. A lighting mode change
        // replaces a swapped material with `from`'s variant, which would undo
        // what made the copy (`faded_additive`, `show_look`).
    }

    /// Drops the entries of materials that are gone.
    fn prune(&mut self, materials: &Assets<OdysseyMaterial>) {
        self.scrolling.retain(|(_, id, _)| materials.contains(*id));
        self.flipbooks.retain(|(_, id, ..)| materials.contains(*id));
        self.mode_swapped
            .retain(|entry| materials.contains(entry.id));
    }

    /// How many materials scroll and flip (`facts`).
    pub fn counts(&self) -> (usize, usize) {
        (self.scrolling.len(), self.flipbooks.len())
    }
}

/// How fast an animated surface (water, screens) scrolls: its texture's
/// direction scaled by this each second. It is KotOR.js's speed
/// (`ShaderOdysseyModel.ts`). It was reone's 250 until the owner said of
/// Peragus's force cage on 18 November 2026: "the force cage animation is
/// moving way too fast". [verify: the games' own rate; neither engine's
/// number is measured against the executable.]
const UV_ANIMATION_SPEED: f32 = 50.0;

/// A lit blade's segment light spans from `0.3` to `0.8` of the blade length
/// (`centre = 0.55`, `half = 0.25`), reaching this far (metres) at this
/// strength, with its colour eased toward white (a blade's core is white).
const BLADE_LIGHT_CENTRE: f32 = 0.55;
const BLADE_LIGHT_HALF: f32 = 0.25;
const BLADE_LIGHT_RADIUS: f32 = 4.5;
const BLADE_LIGHT_STRENGTH: f32 = 0.95;
const BLADE_LIGHT_WHITE: f32 = 0.08;
/// How many times as bright a blade's core is drawn under the options'
/// Enhanced lighting (`rolloff`). The core then passes white, and bloom
/// spreads a glow of the blade's colour around it. This is our chosen
/// value. The glow sprites around the core and the trail are drawn as they
/// are. The sprites overlap, so their sum already passes white there.
const BLADE_CORE_GLOW: f32 = 1.85;
/// Outer saber sheath gamma-space boost (`<= 1.5` stays in `legacy_blend` for saturated skirt + bloom).
const BLADE_GLOW: f32 = 1.22;

/// Extra reach added to every light's radius: a light is a candidate while
/// the camera is within its radius plus this, so it eases in before the
/// player reaches its edge. Our chosen margin.
const LIGHT_RADIUS_BIAS: f32 = 64.0;

/// One entity per drawable mesh, placed by its model's offset and its node's
/// rest-pose world transform. A scene that replaces another (a module
/// installed) despawns the old one first; its meshes, materials and
/// images go with their last handles.
/// The asset stores spawning a model writes to.
pub(crate) struct Stores<'a> {
    pub meshes: &'a mut dyn Shelf<Mesh>,
    pub materials: &'a mut dyn Shelf<OdysseyMaterial>,
    pub bindposes: &'a mut dyn Shelf<SkinnedMeshInverseBindposes>,
    /// Emitters' particle lists (`model_fx::Spray`).
    pub buffers: &'a mut dyn Shelf<ShaderBuffer>,
    pub sway: Sway<'a>,
    /// Blades drawn as tubes (`saber_capsule`), and the box and materials
    /// they share.
    pub capsules: &'a mut dyn Shelf<crate::saber_capsule::CapsuleMaterial>,
    pub looks: &'a mut crate::saber_capsule::Looks,
}

/// How a mesh that dangles gets its place in the sway list.
pub(crate) enum Sway<'a> {
    Now(&'a mut kjk_game::dangly::SwaySlots),
    /// On another thread, which has no sway list. The main thread takes the
    /// places later (`parted_spawn`).
    Later(&'a mut Vec<LateSway>),
}

/// A mesh that dangles and has no place in the sway list yet.
pub(crate) struct LateSway {
    pub mesh: AssetId<Mesh>,
    pub entity: Entity,
    pub dangly: asset_odyssey::model::DanglyIr,
}

/// The asset stores as a system takes them.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ModelAssets<'w> {
    pub meshes: ResMut<'w, Assets<Mesh>>,
    pub materials: ResMut<'w, Assets<OdysseyMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    pub bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    pub buffers: ResMut<'w, Assets<ShaderBuffer>>,
    sway: ResMut<'w, kjk_game::dangly::SwaySlots>,
    pub capsules: ResMut<'w, Assets<crate::saber_capsule::CapsuleMaterial>>,
    looks: ResMut<'w, crate::saber_capsule::Looks>,
}

impl ModelAssets<'_> {
    /// The images (for a `Spawner`'s textures) and the stores its models
    /// go to.
    pub fn split(&mut self) -> (&mut Assets<Image>, Stores<'_>) {
        (
            &mut self.images,
            Stores {
                meshes: &mut *self.meshes,
                materials: &mut *self.materials,
                bindposes: &mut *self.bindposes,
                buffers: &mut *self.buffers,
                sway: Sway::Now(&mut self.sway),
                capsules: &mut *self.capsules,
                looks: &mut self.looks,
            },
        )
    }
}

/// What spawning models counted, for the scene's dump.
#[derive(Default)]
pub(crate) struct Tally {
    pub drawn: usize,
    lightmapped: usize,
    hidden: usize,
    skinned_meshes: usize,
    dangly: usize,
    /// The placeables' meshes that take their baked light
    /// (`placeable_light`).
    vertex_lit: usize,
    /// The see-through room meshes cut into pieces, and their pieces.
    split: [usize; 2],
    animated: usize,
    additive_without_hint: usize,
    unweighted_skins: Vec<String>,
    surfaces: BTreeMap<&'static str, usize>,
    envmaps: BTreeMap<&'static str, usize>,
    /// Static room sub-meshes folded into merged buckets, and the resulting merged draw count.
    pub room_parts_merged: usize,
    pub room_merged_draws: usize,
    /// Static placeable sub-meshes folded into merged buckets, and the resulting merged draw count.
    pub prop_parts_merged: usize,
    pub prop_merged_draws: usize,
    /// Immutable meshes reused from `Spawner::mesh_cache` across identical instances.
    pub mesh_cache_hits: usize,
    /// Dead static `NodeIr` entities skipped on pure-static unreferenced rooms.
    pub room_nodes_pruned: usize,
}

/// Content-addressed key for deduplicating immutable `Mesh` assets across identical instances.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct MeshCacheKey {
    digest: [u8; 16],
    verts: u32,
    indices: u32,
    flags: u8,
}

impl MeshCacheKey {
    /// The key as `SharedImages::body_meshes` takes it.
    fn bytes(&self) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[..16].copy_from_slice(&self.digest);
        bytes[16..20].copy_from_slice(&self.verts.to_le_bytes());
        bytes[20..24].copy_from_slice(&self.indices.to_le_bytes());
        bytes[24] = self.flags;
        bytes
    }
}

/// Merge bucket key for static rigid sub-meshes within a room or placeable model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct StaticMergeKey {
    material: AssetId<OdysseyMaterial>,
    has_normals: bool,
    ray_room: bool,
    usage_bits: u8,
    cell_xy: (i32, i32),
}

/// What `Spawner::mesh` needs to put a static part into its model's merge
/// buckets instead of drawing it alone.
struct StaticMerge<'a> {
    /// The part's index among the model's meshes.
    part_index: usize,
    /// Whether the part's vertex light comes from the bake, and whether it
    /// is a room's light per corner (`BakedLightMeshes`).
    lit: Option<bool>,
    /// Which nodes can move (`dynamic_nodes`).
    dynamic: &'a [bool],
    /// Every node's rest pose (`node_rest_transforms`).
    rest: &'a [Mat4],
    /// Whether the model is a room, which may split its buckets by cell.
    room: bool,
    buckets: &'a mut BTreeMap<StaticMergeKey, Vec<PendingStaticPart>>,
}

/// A static part waiting in a merge bucket, its vertex data copied out.
struct PendingStaticPart {
    part_index: usize,
    /// Whether its vertex light comes from the bake, and whether it is a
    /// room's light per corner.
    lit: Option<bool>,
    node: usize,
    material: Handle<OdysseyMaterial>,
    usage: RenderAssetUsages,
    has_vertex_light: bool,
    positions: Vec<[f32; 3]>,
    normals: Option<Vec<[f32; 3]>>,
    uv1: Vec<[f32; 2]>,
    uv2: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
    ray_tris: Option<Vec<crate::ray_structures::RayTriLocal>>,
}

/// Decoded small mip (`<= 64 px`) of a diffuse texture for fast per-triangle
/// UV sampling when building `RayTriSurface` metadata at scene spawn.
struct SmallTex {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl SmallTex {
    fn from_ir(texture: &TextureIr) -> Option<Self> {
        let size = |level: usize| {
            (
                (texture.width as usize >> level).max(1),
                (texture.height as usize >> level).max(1),
            )
        };
        let level = (0..texture.mips.len())
            .find(|&level| size(level).0.max(size(level).1) <= 64)
            .or(texture.mips.len().checked_sub(1))?;
        let (width, height) = size(level);
        let data = &texture.mips[level];
        let rgba = match texture.encoding {
            Encoding::Rgba8 => (data.len() >= width * height * 4).then(|| data.clone())?,
            Encoding::Rgba16Float => asset_odyssey::lightmap::decode_rgba16f(data, width, height)?,
            Encoding::Bc1 | Encoding::Bc1Holes => {
                fmt_odyssey::dxt::decode(data, width, height, false)?
            }
            Encoding::Bc3 | Encoding::Bc5 | Encoding::Bc7 => {
                asset_odyssey::texture::level_rgba(texture.encoding, data, width, height)?
            }
        };
        if rgba.len() < width * height * 4 {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    fn sample_srgb(&self, uv: [f32; 2]) -> [f32; 3] {
        let u = uv[0].rem_euclid(1.0);
        let v = uv[1].rem_euclid(1.0);
        let x = ((u * self.width as f32).floor() as usize).min(self.width - 1);
        let y = ((v * self.height as f32).floor() as usize).min(self.height - 1);
        let o = (y * self.width + x) * 4;
        [
            f32::from(self.rgba[o]) / 255.0,
            f32::from(self.rgba[o + 1]) / 255.0,
            f32::from(self.rgba[o + 2]) / 255.0,
        ]
    }
}

/// Fewest triangles of a slice that `build_ray_tris` gives a thread. A mesh
/// of fewer than twice as many stays on the calling thread.
const RAY_TRIS_SLICE: usize = 4096;

/// Builds per-triangle local-space surface metadata (`RayTriLocal`) for a
/// room mesh part. Each triangle's record depends on that triangle alone, so
/// the triangles are worked in slices on several threads
/// (`session::par_slices`).
#[allow(clippy::too_many_arguments)]
fn build_ray_tris(
    positions: &[[f32; 3]],
    uv1: &[[f32; 2]],
    indices: &[u32],
    xform: Mat4,
    tex: Option<&SmallTex>,
    self_illum: [f32; 3],
    diffuse: [f32; 3],
    lamp_texels: bool,
) -> Vec<crate::ray_structures::RayTriLocal> {
    let mesh = (positions, uv1, xform, tex);
    let light = (self_illum, diffuse, lamp_texels);
    build_ray_tris_cut(mesh, light, indices, RAY_TRIS_SLICE).0
}

/// A mesh part as `build_ray_tris_cut` reads it: its positions, its second
/// texture coordinates, its node's transform and its small texture.
type RayTriMesh<'a> = (&'a [[f32; 3]], &'a [[f32; 2]], Mat4, Option<&'a SmallTex>);

/// The lowest and the highest corner of a model at rest.
type Corners = (Vec3, Vec3);

/// `build_ray_tris` with slices of at least `min` triangles. It also gives
/// how many slices were worked.
fn build_ray_tris_cut(
    (positions, uv1, xform, tex): RayTriMesh<'_>,
    (self_illum, diffuse, lamp_texels): ([f32; 3], [f32; 3], bool),
    indices: &[u32],
    min: usize,
) -> (Vec<crate::ray_structures::RayTriLocal>, usize) {
    let slices = std::sync::atomic::AtomicUsize::new(0);
    let records = session::par_slices(indices.as_chunks::<3>().0, min, |triangles| {
        slices.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ray_tris_of(
            positions,
            uv1,
            triangles,
            xform,
            tex,
            (self_illum, diffuse),
            lamp_texels,
        )
    });
    (records, slices.into_inner())
}

/// `build_ray_tris` over `triangles` on the calling thread.
fn ray_tris_of(
    positions: &[[f32; 3]],
    uv1: &[[f32; 2]],
    triangles: &[[u32; 3]],
    xform: Mat4,
    tex: Option<&SmallTex>,
    (self_illum, diffuse): ([f32; 3], [f32; 3]),
    lamp_texels: bool,
) -> Vec<crate::ray_structures::RayTriLocal> {
    let glow_lin = [
        self_illum[0].max(0.0).powf(2.2),
        self_illum[1].max(0.0).powf(2.2),
        self_illum[2].max(0.0).powf(2.2),
    ];
    let has_glow = glow_lin[0].max(glow_lin[1]).max(glow_lin[2]) > 0.005;
    let mut out = Vec::with_capacity(triangles.len());
    for &[a, b, c] in triangles {
        let (Some(pa), Some(pb), Some(pc)) = (
            positions.get(a as usize),
            positions.get(b as usize),
            positions.get(c as usize),
        ) else {
            out.push(crate::ray_structures::RayTriLocal {
                albedo_flags: crate::ray_structures::pack_albedo_flags([0.42; 3], false),
                emissive_rgb9e5: 0,
                local_normal: [0.0, 0.0, 1.0],
            });
            continue;
        };
        let wa = xform.transform_point3(Vec3::from_array(*pa));
        let wb = xform.transform_point3(Vec3::from_array(*pb));
        let wc = xform.transform_point3(Vec3::from_array(*pc));
        let n = (wb - wa).cross(wc - wa).normalize_or_zero();
        let (lin_rgb, max_srgb) = if let Some(tex) = tex {
            let ua = uv1.get(a as usize).copied().unwrap_or([0.5, 0.5]);
            let ub = uv1.get(b as usize).copied().unwrap_or([0.5, 0.5]);
            let uc = uv1.get(c as usize).copied().unwrap_or([0.5, 0.5]);
            let taps = [
                [(ua[0] + ub[0] + uc[0]) / 3.0, (ua[1] + ub[1] + uc[1]) / 3.0],
                [
                    0.6 * ua[0] + 0.2 * ub[0] + 0.2 * uc[0],
                    0.6 * ua[1] + 0.2 * ub[1] + 0.2 * uc[1],
                ],
                [
                    0.2 * ua[0] + 0.6 * ub[0] + 0.2 * uc[0],
                    0.2 * ua[1] + 0.6 * ub[1] + 0.2 * uc[1],
                ],
                [
                    0.2 * ua[0] + 0.2 * ub[0] + 0.6 * uc[0],
                    0.2 * ua[1] + 0.2 * ub[1] + 0.6 * uc[1],
                ],
            ];
            let mut sum_lin = [0.0f32; 3];
            let mut max_s = 0.0f32;
            for uv in taps {
                let s = tex.sample_srgb(uv);
                max_s = max_s.max(s[0].max(s[1]).max(s[2]));
                sum_lin[0] += s[0].powf(2.2);
                sum_lin[1] += s[1].powf(2.2);
                sum_lin[2] += s[2].powf(2.2);
            }
            (
                [sum_lin[0] * 0.25, sum_lin[1] * 0.25, sum_lin[2] * 0.25],
                max_s,
            )
        } else {
            let d = [
                diffuse[0].clamp(0.0, 1.0).powf(2.2),
                diffuse[1].clamp(0.0, 1.0).powf(2.2),
                diffuse[2].clamp(0.0, 1.0).powf(2.2),
            ];
            (d, diffuse[0].max(diffuse[1]).max(diffuse[2]))
        };
        let albedo = [
            lin_rgb[0].clamp(0.03, 0.85),
            lin_rgb[1].clamp(0.03, 0.85),
            lin_rgb[2].clamp(0.03, 0.85),
        ];
        let emissive = if has_glow {
            let lamp_mask = if lamp_texels {
                let t = ((max_srgb - 0.65) / 0.25).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } else {
                1.0
            };
            [
                lin_rgb[0] * glow_lin[0] * lamp_mask,
                lin_rgb[1] * glow_lin[1] * lamp_mask,
                lin_rgb[2] * glow_lin[2] * lamp_mask,
            ]
        } else {
            [0.0; 3]
        };
        let is_emissive = emissive[0].max(emissive[1]).max(emissive[2]) > 0.01;
        out.push(crate::ray_structures::RayTriLocal {
            albedo_flags: crate::ray_structures::pack_albedo_flags(albedo, is_emissive),
            emissive_rgb9e5: if is_emissive {
                crate::ray_structures::pack_rgb9e5(emissive)
            } else {
                0
            },
            local_normal: n.to_array(),
        });
    }
    out
}

/// The lowercase names of the nodes `clip` keys, by a track or a controller setting.
fn clip_node_names<'c>(
    clip: &'c asset_odyssey::anim::AnimationIr,
) -> impl Iterator<Item = String> + 'c {
    let tracks = clip.tracks.iter().map(|track| &track.node);
    let settings = clip.settings.iter().map(|setting| &setting.node);
    tracks.chain(settings).map(|name| name.to_ascii_lowercase())
}

/// Which nodes of `placed` can move, by node index. A node moves when a clip
/// keys it: the model's starting clip, one of its own clips, or a clip of a
/// conversation's stunt model. A stunt clip is bound to a placeable's nodes
/// by name (`animator`), so `stunt_nodes` holds every node name those clips
/// key. Every node under a moving node moves with it.
fn dynamic_nodes(placed: &Placed, stunt_nodes: &std::collections::HashSet<String>) -> Vec<bool> {
    let keyed: std::collections::HashSet<String> = (placed.clip.as_deref().into_iter())
        .chain(placed.ir.animations.iter())
        .flat_map(clip_node_names)
        .collect();
    let mut dynamic: Vec<bool> = (placed.ir.nodes.iter())
        .map(|node| {
            let name = node.name.to_ascii_lowercase();
            keyed.contains(&name) || stunt_nodes.contains(&name)
        })
        .collect();
    // Propagate to descendants (fixed-point handles out-of-order parent indices).
    let mut changed = true;
    while changed {
        changed = false;
        for (idx, node) in placed.ir.nodes.iter().enumerate() {
            if !dynamic[idx]
                && let Some(parent) = node.parent
                && dynamic.get(parent).copied().unwrap_or(false)
            {
                dynamic[idx] = true;
                changed = true;
            }
        }
    }
    dynamic
}

fn node_parent(
    model_root: Entity,
    nodes: &[Entity],
    rest_xforms: &[Mat4],
    node: usize,
) -> (Entity, Transform) {
    if let Some(&entity) = nodes.get(node) {
        (entity, Transform::IDENTITY)
    } else {
        let m = rest_xforms.get(node).copied().unwrap_or(Mat4::IDENTITY);
        (model_root, Transform::from_matrix(m))
    }
}

/// The rest pose of every node in `nodes`, in the model's space. It is built
/// from each node's own position and turn, exactly as `Spawner::model` builds
/// the node entities, so a merged or pruned mesh stands where its node would
/// hold it. The node's stored `world` matrix is not used, because models built
/// by hand (the probes' among them) leave it at identity. A rest pose has no
/// scale or mirroring, as a node keeps only a position and a turn.
fn node_rest_transforms(nodes: &[asset_odyssey::model::NodeIr]) -> Vec<Mat4> {
    let n = nodes.len();
    let mut resolved: Vec<Option<Mat4>> = vec![None; n];
    fn compute(
        idx: usize,
        nodes: &[asset_odyssey::model::NodeIr],
        resolved: &mut [Option<Mat4>],
        depth: usize,
    ) -> Mat4 {
        if let Some(m) = resolved[idx] {
            return m;
        }
        let node = &nodes[idx];
        let [x, y, z, w] = node.rotation;
        let local = Transform::from_translation(Vec3::from_array(node.translation))
            .with_rotation(Quat::from_xyzw(x, y, z, w))
            .to_matrix();
        let m = match node.parent {
            Some(p) if p < nodes.len() && p != idx && depth < nodes.len() => {
                compute(p, nodes, resolved, depth + 1) * local
            }
            _ => local,
        };
        resolved[idx] = Some(m);
        m
    }
    for idx in 0..n {
        let _ = compute(idx, nodes, &mut resolved, 0);
    }
    resolved
        .into_iter()
        .map(|m| m.unwrap_or(Mat4::IDENTITY))
        .collect()
}

/// The attributes a mesh's key reads, each with the id the key holds for
/// it. The key also reads the indices.
const KEY_ATTRIBUTES: [(u8, bevy::mesh::MeshVertexAttribute); 13] = [
    (0, Mesh::ATTRIBUTE_POSITION),
    (1, Mesh::ATTRIBUTE_NORMAL),
    (2, Mesh::ATTRIBUTE_UV_0),
    (3, Mesh::ATTRIBUTE_UV_1),
    (4, Mesh::ATTRIBUTE_COLOR),
    (5, Mesh::ATTRIBUTE_JOINT_INDEX),
    (6, Mesh::ATTRIBUTE_JOINT_WEIGHT),
    (7, Mesh::ATTRIBUTE_TANGENT),
    (8, kjk_game::skin_slopes::JOINTS),
    (9, kjk_game::skin_slopes::OWN[0]),
    (10, kjk_game::skin_slopes::OWN[1]),
    (11, kjk_game::skin_slopes::MORE[0]),
    (12, kjk_game::skin_slopes::MORE[1]),
];

fn mesh_cache_key(
    mesh: &Mesh,
    usage: RenderAssetUsages,
    whole_skin: bool,
    split_head: bool,
) -> MeshCacheKey {
    let mut hasher = blake3::Hasher::new();
    let mut flags =
        (usage.bits() & 0x0f) | (u8::from(whole_skin) << 4) | (u8::from(split_head) << 5);
    let mut verts = 0u32;
    let mut buffers: [&[u8]; KEY_ATTRIBUTES.len() + 1] = [&[]; KEY_ATTRIBUTES.len() + 1];
    let mut count = 0;
    for (id, attr) in KEY_ATTRIBUTES {
        if let Some(values) = mesh.attribute(attr) {
            if id == 1 {
                flags |= 1 << 6;
            }
            if id == 5 {
                flags |= 1 << 7;
            }
            hasher.update(&[id]);
            let bytes = values.get_bytes();
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            buffers[count] = bytes;
            count += 1;
            if id == 0 {
                verts = values.len() as u32;
            }
        }
    }
    let mut indices = 0u32;
    if let Some(idx) = mesh.indices() {
        indices = idx.len() as u32;
        let width: u8 = match idx {
            Indices::U16(_) => 16,
            Indices::U32(_) => 32,
        };
        hasher.update(&[width]);
        hasher.update(&(indices as u64).to_le_bytes());
        if let Some(bytes) = mesh.get_index_buffer_bytes() {
            buffers[count] = bytes;
            count += 1;
        }
    }
    hash_buffers(&mut hasher, &buffers[..count]);
    let full = hasher.finalize();
    let mut digest = [0u8; 16];
    digest.copy_from_slice(&full.as_bytes()[..16]);
    MeshCacheKey {
        digest,
        verts,
        indices,
        flags,
    }
}

/// Bytes of mesh data that `hash_buffers` hashes as one piece on a thread.
const HASH_PIECE: usize = 1 << 20;

/// Feeds the contents of `buffers` to `hasher`. It first feeds the number
/// of buffers and each buffer's length, then one byte for the way it hashes
/// them. When the buffers hold two pieces of `HASH_PIECE` bytes or less,
/// their bytes are fed as they are (byte 0). Otherwise each buffer is cut
/// in pieces of `HASH_PIECE` bytes, the pieces are hashed on several
/// threads, and their hashes are fed in their order (byte 1). The way and
/// the cut depend only on the lengths, which are fed first, so equal
/// buffers always give equal hashes, and the number of threads changes
/// nothing. A room of baked rock walls holds tens of megabytes of mesh
/// data.
fn hash_buffers(hasher: &mut blake3::Hasher, buffers: &[&[u8]]) {
    hash_buffers_cut(hasher, buffers, HASH_PIECE);
}

/// `hash_buffers` with pieces of `piece` bytes.
fn hash_buffers_cut(hasher: &mut blake3::Hasher, buffers: &[&[u8]], piece: usize) {
    hasher.update(&(buffers.len() as u64).to_le_bytes());
    for buffer in buffers {
        hasher.update(&(buffer.len() as u64).to_le_bytes());
    }
    let total: usize = buffers.iter().map(|buffer| buffer.len()).sum();
    if total <= 2 * piece {
        hasher.update(&[0]);
        for buffer in buffers {
            hasher.update(buffer);
        }
        return;
    }
    hasher.update(&[1]);
    let pieces: Vec<&[u8]> = (buffers.iter())
        .flat_map(|buffer| buffer.chunks(piece))
        .collect();
    let hashes = session::par_slices(&pieces, 1, |pieces| {
        (pieces.iter())
            .map(|piece| *blake3::hash(piece).as_bytes())
            .collect()
    });
    for hash in &hashes {
        hasher.update(hash);
    }
}

/// One mesh of `parts`, in the model root's space: each part's vertices
/// placed by its node's rest pose (`node_rest_transforms`). A rest pose only
/// moves and turns, so triangles keep their winding and normals only turn.
fn merge_static_parts(parts: &[PendingStaticPart], rest_xforms: &[Mat4]) -> Mesh {
    let total_verts: usize = parts.iter().map(|p| p.positions.len()).sum();
    let total_indices: usize = parts.iter().map(|p| p.indices.len()).sum();
    let has_normals = parts.first().is_some_and(|p| p.normals.is_some());
    let usage = parts
        .first()
        .map_or(RenderAssetUsages::RENDER_WORLD, |p| p.usage);

    let mut positions = Vec::with_capacity(total_verts);
    let mut normals = has_normals.then(|| Vec::with_capacity(total_verts));
    let mut uv1 = Vec::with_capacity(total_verts);
    let mut uv2 = Vec::with_capacity(total_verts);
    let mut colors = Vec::with_capacity(total_verts);
    let mut indices = Vec::with_capacity(total_indices);

    for p in parts {
        let base = positions.len() as u32;
        let m = rest_xforms.get(p.node).copied().unwrap_or(Mat4::IDENTITY);
        let place = |v: &[f32; 3]| m.transform_point3(Vec3::from_array(*v)).to_array();
        let turn = |v: &[f32; 3]| m.transform_vector3(Vec3::from_array(*v)).to_array();
        positions.extend(p.positions.iter().map(place));
        if let (Some(dst), Some(src)) = (&mut normals, &p.normals) {
            dst.extend(src.iter().map(turn));
        }
        uv1.extend_from_slice(&p.uv1);
        uv2.extend_from_slice(&p.uv2);
        colors.extend_from_slice(&p.colors);
        indices.extend(p.indices.iter().map(|&i| base + i));
    }

    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    if let Some(normals) = normals {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv1);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv2);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Turns placed models into Bevy entities, meshes and materials: a scene's
/// all at once (`spawn_scene`), or weapons armed later (`armory`). It holds
/// the textures' images by name, the materials made so far (shared by
/// meshes alike), the flip-books and scrolling materials met, and counts.
pub(crate) struct Spawner<'t> {
    pub textures: BTreeMap<&'t str, Handle<Image>>,
    irs: &'t BTreeMap<String, TextureIr>,
    shared: Option<&'t SharedImages>,
    /// The area's default environment map (`are.DefaultEnvMap`), used when a
    /// texture's TXI specifies `envmaptexture DEFAULT`.
    pub default_envmap: Option<&'t str>,
    /// True when `irs` belongs to `ActiveScenes` (area meshes can look up stock
    /// textures in `ActiveScenes` lazily instead of storing a fallback `Arc`).
    in_scene_textures: bool,
    /// The cut-out textures' images with rescaled mips (`Cutouts`).
    cutouts: Cutouts<'t>,
    /// Decoded `<= 64 px` diffuse mips cached per spawn for building `RayTriSurface`.
    small_tex: BTreeMap<&'t str, Option<SmallTex>>,
    /// The stored lightmaps that baked ones replace in `irs`
    /// (`LoadedScene::stored_lightmaps`). Empty but for an area's scene.
    stored: &'t BTreeMap<String, TextureIr>,
    /// Synthesized unlit room lightmap names loaded from `unlit_maps.txt`.
    unlit_lightmaps: &'t BTreeSet<String>,
    /// Room meshes with synthesized unlit lightmap coordinates applied, keyed
    /// by model index in `LoadedScene::models`.
    unlit_room_meshes: &'t BTreeMap<usize, Arc<Vec<asset_odyssey::model::MeshIr>>>,
    /// One image per frame for each flip-book diffuse, and its rate.
    frames: BTreeMap<&'t str, (Vec<Handle<Image>>, f32)>,
    area: AreaLight,
    cache: BTreeMap<MaterialKey<'t>, Handle<OdysseyMaterial>>,
    pub flipbooks: Vec<(Handle<OdysseyMaterial>, Vec<Handle<Image>>, f32)>,
    pub scrolling: Vec<(Handle<OdysseyMaterial>, Vec2)>,
    mode_swapped: Vec<ModeSwapped>,
    enhanced: bool,
    pub tally: Tally,
    /// The room whose model is spawned now. Its meshes carry the room as
    /// their `MeshTag` (the room's index plus 1), which tells the shader
    /// which fight's lights reach them (`GpuLight::unseen`). `None` for any
    /// other model, whose meshes carry no tag.
    pub room: Option<usize>,
    /// The room spawned now has a floor, so it is neither a sky nor a
    /// backdrop. Each of its meshes that writes depth then gets an
    /// acceleration structure, which stops a fight's light under Ultra
    /// (`ray_structures::RayRoom`).
    pub walled: bool,
    /// The model the meshes spawned now are part of, for their tag
    /// (`owner_tag`). A head or a weapon hung on a body is part of the
    /// body, including multi-hop attachments such as headgear on a head.
    /// `None` for a room, or for a model with no place in the scene.
    pub owner: Option<usize>,
    /// Root owner resolved for each spawned model index so multi-hop hooked
    /// attachments (e.g. headgear hooked on a head hooked on a body) inherit
    /// the body's owner tag and light probe slot.
    owners: BTreeMap<usize, usize>,
    /// The model spawned now has a solid surface, opaque and not a room's,
    /// in an area with shadows. Such a placeable casts a shadow as a box
    /// (`shadows::ShadowBox`).
    pub solid: bool,
    /// The models spawned now are characters, or what they wear and hold.
    /// Each gets shadow meshes for its tiles (`shadow_tiles::bake`). A
    /// placeable gets none: its kept tiles are drawn once.
    pub bakes: bool,
    /// The models spawned now are weapons armed during play, outside the
    /// scene's models. Their meshes are marked `light_probes::Unowned`, and
    /// take the number of the body they hang on once they are hung.
    pub unowned: bool,
    /// The baked light of the placeable spawned now, under the baked trial
    /// (`placeable_light`). Each of its meshes with light for every vertex
    /// takes it as its vertex colour.
    pub vertex_light: Option<std::sync::Arc<kjk_game::placeable_light::BakedPlaceable>>,
    /// The number in the scene of the model `vertex_light` belongs to.
    pub light_model: usize,
    /// The meshes that carry light from the bake in their vertices
    /// (`BakedLightMeshes`).
    pub light_meshes: BakedLightMeshes,
    /// Whether those meshes keep their data in main memory
    /// (`KeepBakeLitMeshes`).
    pub keep_lit: bool,
    /// Whether the part being spawned keeps its data so.
    keep_part: bool,
    /// The part being spawned when its light comes from the bake: its index
    /// among the model's meshes, and whether it is a room's light per
    /// corner.
    lit_part: Option<(usize, bool)>,
    /// Whether rigid static sub-meshes of this non-room model may merge intra-model.
    pub merge_prop: bool,
    /// Whether external systems (`own_fx`, hooked children) reference this room's `SceneModel.nodes`.
    pub room_referenced: bool,
    /// The lowercase names of the nodes that the clips of the area's
    /// conversation stunt models key (`dynamic_nodes`). A placeable's node
    /// with one of these names is never merged, as a cutscene can move it.
    pub stunt_nodes: std::collections::HashSet<String>,
    /// Deduplicated immutable `Mesh` assets shared across identical instances (`(handle, whole_skin_bounds)`).
    mesh_cache: std::collections::HashMap<MeshCacheKey, (Handle<Mesh>, bool)>,
    /// Whether the model being spawned is a dressed body or its head
    /// (`kjk_game::remade`). Its meshes are also looked up among those that
    /// earlier spawns made (`SharedImages::body_meshes`), so soldiers in the
    /// same armour share them, whenever each of them came.
    dressed: bool,
    /// The skin tone of the model that is spawned now, when the file of its
    /// person gives one (`kjk_game::remade::skin_tone`).
    skin_tone: Option<[f32; 3]>,
    /// The models spawned now came in portions (`kjk_game::arrival`). All their
    /// skinned meshes are looked up there too, and their shadow meshes are made
    /// off the frame.
    pub arrived: bool,
    rest_box: Option<(Vec3, Vec3)>,
    /// The glow maps, height maps and paint coats of its materials.
    pub(crate) maps: kjk_game::material_maps::AreaMaps,
    /// Its area's look file, when it has one: the materials take its
    /// weather (`weather_of`).
    pub(crate) look: Option<Arc<kjk_game::look_file::Look>>,
    /// The area's remaster data, whose rooms and models may be replaced
    /// (`replacement`). None draws every model as it is.
    pub(crate) area_data: Option<Arc<kjk_game::area_data::AreaData>>,
    /// Render cell owning entities spawned by this `Spawner` (`RenderCell::NONE`
    /// for standalone non-cell spawns).
    pub(crate) render_cell: RenderCell,
    /// When `true`, spawned entities are tagged with `DormantCell` (hidden resident cell).
    pub(crate) dormant: bool,
    /// Render streaming slot tagged onto spawned `RayRoom` meshes (`PR 2.3`).
    pub(crate) ray_slot: Option<kjk_game::vram_pool::StreamSlot>,
    /// Advisory vertex/index byte total of newly uploaded meshes in this spawn (`H3`).
    pub(crate) mesh_bytes_added: usize,
}

/// Builds the cut-out images that spawns of this frame reserved and use
/// (`Cutouts::use_texture`), before the frame is drawn.
fn build_cutouts(scenes: Option<Res<ActiveScenes>>, mut images: ResMut<Assets<Image>>) {
    let Some(scenes) = scenes else { return };
    for (_, entry) in scenes.iter() {
        // The thread that makes a cell's entities builds these images too
        // (`parted_spawn`).
        if !matches!(entry.state, CellRenderState::PendingSpawn { .. }) {
            entry.scene.images.fill_cutouts(&mut *images);
        }
    }
}

/// No stored lightmap, for a scene that shows no bake.
static NO_STORED: BTreeMap<String, TextureIr> = BTreeMap::new();
/// No synthesized unlit room lightmap names.
static NO_UNLIT_LIGHTMAPS: BTreeSet<String> = BTreeSet::new();
/// No synthesized unlit room mesh overrides.
static NO_UNLIT_ROOM_MESHES: BTreeMap<usize, Arc<Vec<asset_odyssey::model::MeshIr>>> =
    BTreeMap::new();

/// The cut-out textures of one spawn whose mips are rescaled for Enhanced
/// lighting (`rescaled_cutout_ir`). They are found only under Enhanced
/// lighting (`Spawner::prepare_enhanced`).
#[derive(Default)]
struct Cutouts<'t> {
    /// The images of each cut-out texture and of its flip-book frames. An
    /// image that was not loaded yet is only reserved here. It is built once
    /// a material uses it (`use_texture`).
    images: BTreeMap<&'t str, VariantImages>,
    /// The cut-out textures whose images are reserved and not built yet.
    pending: BTreeSet<&'t str>,
    /// The cut-out textures that a material of this spawn uses.
    used: BTreeSet<&'t str>,
    /// One copy of each stock texture that a cut-out material keeps for a
    /// change of lighting mode (`stock_texture`).
    stock: BTreeMap<&'t str, Arc<TextureIr>>,
    /// The bytes of the cut-out textures that materials of this spawn use
    /// (the `cutout_mips` fact).
    bytes: usize,
}

impl<'t> Cutouts<'t> {
    /// Notes that a material uses the cut-out images of texture `name`. If
    /// they are only reserved, they are queued for `build_cutouts`.
    fn use_texture(
        &mut self,
        name: &'t str,
        (irs, shared): (&'t BTreeMap<String, TextureIr>, Option<&SharedImages>),
    ) {
        if !self.images.contains_key(name) || !self.used.insert(name) {
            return;
        }
        if let Some(texture) = irs.get(name) {
            self.bytes += texture.mips_byte_size();
        }
        if self.pending.remove(name)
            && let Some(shared) = shared
            && let Some(texture) = self.stock_texture(name, (irs, Some(shared)))
        {
            shared.queue_cutout(texture, self.images[name].clone());
        }
    }

    /// One copy of the stock texture `name` for this spawn. It is shared with
    /// every other spawn of the area when there are shared images.
    fn stock_texture(
        &mut self,
        name: &'t str,
        (irs, shared): (&'t BTreeMap<String, TextureIr>, Option<&SharedImages>),
    ) -> Option<Arc<TextureIr>> {
        let texture = irs.get(name)?;
        let kept = self.stock.entry(name).or_insert_with(|| match shared {
            Some(shared) => shared.texture(name, texture),
            None => Arc::new(texture.clone()),
        });
        Some(kept.clone())
    }
}

/// The weather a material of the area takes (`material::WeatherParams`),
/// or none in an area without a look file. A room's floor takes the
/// puddles. A room's surface, or one with a `_rm` map, gets wet. Water
/// takes neither.
fn weather_of(
    look: Option<&kjk_game::look_file::AreaLook>,
    is_room: bool,
    not_water: bool,
    has_rm: bool,
) -> Option<crate::material::WeatherParams> {
    let look = look?;
    let water = if is_room && not_water {
        look.water_amount
    } else {
        0.0
    };
    let wet = if not_water && (is_room || has_rm) {
        look.wet
    } else {
        Vec4::ZERO
    };
    let rain = if look.rain.is_some() && wet != Vec4::ZERO {
        Vec4::new(look.rain_amount(), 1.0, 0.0, 0.0)
    } else {
        Vec4::ZERO
    };
    Some(crate::material::WeatherParams {
        area: Vec4::new(
            water,
            look.dry_floor_roughness,
            look.height_fog_density,
            look.height_fog_floor_y,
        ),
        wet,
        rain,
        sky: look.sky_fog.extend(look.puddle_band),
    })
}

impl<'t> Spawner<'t> {
    /// Makes `entity` a member of the cell whose entities this spawns, if any.
    fn join_cell(&self, commands: &mut Commands, entity: Entity) {
        if self.render_cell == RenderCell::NONE {
            return;
        }
        let mut entity = commands.entity(entity);
        entity.insert(CellMember(self.render_cell));
        if self.dormant {
            entity.insert(DormantCell);
        }
    }

    /// Images for `textures` (each flip-book's frames too).
    pub fn new(
        textures: &'t BTreeMap<String, TextureIr>,
        area: AreaLight,
        images: &mut Assets<Image>,
    ) -> Spawner<'t> {
        let handles = textures
            .iter()
            .map(|(name, texture)| {
                (
                    name.as_str(),
                    images.add(material_image_named(name, texture)),
                )
            })
            .collect();
        Self::with_images(textures, handles, area, images, None)
    }

    /// `new`, taking each texture's image (and flip-book frames) from the
    /// area's `shared` images when still loaded.
    pub fn sharing(
        textures: &'t BTreeMap<String, TextureIr>,
        area: AreaLight,
        images: &mut Assets<Image>,
        shared: &'t SharedImages,
    ) -> Spawner<'t> {
        let handles = textures
            .iter()
            .map(|(name, texture)| (name.as_str(), shared.image(name, texture, images)))
            .collect();
        let frames = textures
            .iter()
            .filter_map(|(name, texture)| {
                Some((
                    name.as_str(),
                    shared.flipbook_images(name, texture, images)?,
                ))
            })
            .collect();
        let mut spawner =
            Self::with_images_and_frames(textures, handles, frames, area, images, Some(shared));
        spawner.maps = shared
            .maps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .share();
        let counted = (shared.counted.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        spawner.maps.know(counted.clone());
        drop(counted);
        spawner.look = shared
            .look
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        spawner.area_data = shared
            .area_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        spawner
    }

    /// `sharing`, additionally consulting process-wide `AssetTexturePool` for
    /// both base textures and flipbook frames (bypassed when `bypass_pool` is
    /// true, e.g. in Studio). Returns the spawner and the images it took
    /// (`record_images`).
    pub(crate) fn sharing_pooled(
        textures: &'t BTreeMap<String, TextureIr>,
        area: AreaLight,
        images: &mut dyn Shelf<Image>,
        shared: &'t SharedImages,
        mut pool: Option<&mut kjk_game::vram_pool::AssetTexturePool>,
        bypass_pool: bool,
    ) -> (Spawner<'t>, Vec<TakenImage>) {
        let mut handles: BTreeMap<&'t str, Handle<Image>> = BTreeMap::new();
        let mut frames: BTreeMap<&'t str, (Vec<Handle<Image>>, f32)> = BTreeMap::new();
        let mut taken = Vec::with_capacity(textures.len());
        for (name, texture) in textures {
            let (handle, bytes, key) =
                shared.image_pooled(name, texture, images, pool.as_deref_mut(), bypass_pool);
            taken.push(TakenImage {
                id: handle.id(),
                bytes,
                key,
            });
            handles.insert(name.as_str(), handle);

            if let Some((fb_handles, fps, fb_recorded)) = shared.flipbook_images_pooled(
                name,
                texture,
                images,
                pool.as_deref_mut(),
                bypass_pool,
            ) {
                taken.extend(
                    (fb_recorded.into_iter()).map(|(key, handle, bytes)| TakenImage {
                        id: handle.id(),
                        bytes,
                        key,
                    }),
                );
                frames.insert(name.as_str(), (fb_handles, fps));
            }
        }
        let mut spawner =
            Self::with_images_and_frames(textures, handles, frames, area, images, Some(shared));
        spawner.maps = shared
            .maps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .share();
        spawner.look = shared
            .look
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        spawner.area_data = shared
            .area_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        (spawner, taken)
    }

    fn take_moving(&mut self) -> Moving {
        Moving {
            scrolling: std::mem::take(&mut self.scrolling),
            flipbooks: std::mem::take(&mut self.flipbooks),
            mode_swapped: std::mem::take(&mut self.mode_swapped),
        }
    }

    fn with_images(
        textures: &'t BTreeMap<String, TextureIr>,
        handles: BTreeMap<&'t str, Handle<Image>>,
        area: AreaLight,
        images: &mut Assets<Image>,
        shared: Option<&'t SharedImages>,
    ) -> Spawner<'t> {
        let frames = textures
            .iter()
            .filter_map(|(name, texture)| Some((name.as_str(), flipbook_images(texture, images)?)))
            .collect();
        Self::with_images_and_frames(textures, handles, frames, area, images, shared)
    }

    fn with_images_and_frames(
        textures: &'t BTreeMap<String, TextureIr>,
        handles: BTreeMap<&'t str, Handle<Image>>,
        frames: BTreeMap<&'t str, (Vec<Handle<Image>>, f32)>,
        area: AreaLight,
        images: &mut dyn Shelf<Image>,
        shared: Option<&'t SharedImages>,
    ) -> Spawner<'t> {
        let enhanced = kjk_game::rolloff::enhanced_in_shaders();
        let mut spawner = Spawner {
            textures: handles,
            irs: textures,
            shared,
            default_envmap: None,
            in_scene_textures: false,
            cutouts: Cutouts::default(),
            small_tex: BTreeMap::new(),
            stored: &NO_STORED,
            unlit_lightmaps: &NO_UNLIT_LIGHTMAPS,
            unlit_room_meshes: &NO_UNLIT_ROOM_MESHES,
            frames,
            area,
            cache: BTreeMap::new(),
            flipbooks: Vec::new(),
            scrolling: Vec::new(),
            mode_swapped: Vec::new(),
            enhanced,
            tally: Tally::default(),
            room: None,
            walled: false,
            owner: None,
            owners: BTreeMap::new(),
            solid: false,
            bakes: false,
            unowned: false,
            vertex_light: None,
            light_model: 0,
            light_meshes: BakedLightMeshes::default(),
            keep_lit: false,
            keep_part: false,
            lit_part: None,
            merge_prop: false,
            room_referenced: false,
            stunt_nodes: std::collections::HashSet::new(),
            mesh_cache: std::collections::HashMap::new(),
            dressed: false,
            skin_tone: None,
            arrived: false,
            rest_box: None,
            maps: kjk_game::material_maps::AreaMaps::default(),
            look: None,
            area_data: None,
            render_cell: RenderCell::NONE,
            dormant: false,
            ray_slot: None,
            mesh_bytes_added: 0,
        };
        spawner.prepare_enhanced(enhanced, images);
        spawner
    }

    /// Sets the Spawner's lighting mode. Under Enhanced lighting, unless
    /// `KJK_ALPHA_MIP_COVERAGE=off` is set, it also finds the images for each
    /// cut-out texture with rescaled mips (`cutouts`). An image still loaded
    /// in the shared images is taken from there. Any other one is only
    /// reserved, and `Cutouts::use_texture` has it built when a material uses it. A
    /// Spawner without shared images builds its cut-out images now, because
    /// no system would build them later.
    pub(crate) fn prepare_enhanced(&mut self, enhanced: bool, images: &mut dyn Shelf<Image>) {
        self.enhanced = enhanced;
        if !enhanced || !kjk_game::render_options::alpha_mip_coverage_enabled() {
            self.cutouts = Cutouts::default();
            return;
        }
        for (name, texture) in self.irs {
            let candidate = texture.facts.blending
                == asset_odyssey::texture::Blending::PunchThrough
                || (kjk_game::render_options::binary_cutout_enabled()
                    && texture.facts.binary_alpha);
            if !candidate || self.cutouts.images.contains_key(name.as_str()) {
                continue;
            }
            let already_loaded = self
                .shared
                .is_some_and(|shared| shared.has_loaded_variant(name, 1, texture, images));
            if !already_loaded && !texture.can_rescale_alpha_mips() {
                continue;
            }
            // A texture that takes another's pixels takes its cut-out images
            // too, also while those are only reserved.
            let source = (texture.facts.shares.as_deref()).and_then(|shares| {
                let source = self.irs.get(shares)?;
                let same = (source.width, source.height) == (texture.width, texture.height);
                let handles = self.cutouts.images.get(shares).filter(|_| same)?.clone();
                Some((handles, self.cutouts.pending.contains(shares)))
            });
            let (handles, pending) =
                source.unwrap_or_else(|| reserve_variant(self.shared, (name, texture), 1, images));
            if pending {
                match self.shared {
                    Some(_) => {
                        self.cutouts.pending.insert(name.as_str());
                    }
                    None => fill_variant(texture, true, &handles, images),
                }
            }
            self.cutouts.images.insert(name.as_str(), handles);
        }
    }

    pub fn materials_made(&self) -> usize {
        self.cache.len()
    }

    /// Uploads `mesh` or reuses an identical immutable mesh from `self.mesh_cache` so Bevy's
    /// binned render phases can hardware-instance identical props and models.
    fn add_cached_mesh(
        &mut self,
        stores: &mut Stores,
        mut mesh: Mesh,
        usage: RenderAssetUsages,
        whole_skin: bool,
        split_head: bool,
        cacheable: bool,
    ) -> (Handle<Mesh>, bool) {
        if cacheable && kjk_game::render_options::share_meshes_enabled() {
            let key = mesh_cache_key(&mesh, usage, whole_skin, split_head);
            if let Some((handle, culled)) = self.mesh_cache.get(&key) {
                self.tally.mesh_cache_hits += 1;
                return (handle.clone(), *culled);
            }
            let bodies = (self.shared.filter(|_| self.dressed)).map(|shared| &shared.body_meshes);
            if let Some(found) = bodies.and_then(|bodies| bodies.find(&key.bytes(), stores.meshes))
            {
                self.tally.mesh_cache_hits += 1;
                self.mesh_cache.insert(key, found.clone());
                return found;
            }
            let culled = if whole_skin {
                mesh.generate_skinned_mesh_bounds().is_ok()
            } else {
                false
            };
            self.mesh_bytes_added = self
                .mesh_bytes_added
                .saturating_add(kjk_game::vram_pool::mesh_vram_bytes(&mesh));
            let handle = stores.meshes.add(mesh);
            if let Some(bodies) = bodies {
                bodies.remember(key.bytes(), (handle.id(), culled), stores.meshes);
            }
            self.mesh_cache.insert(key, (handle.clone(), culled));
            (handle, culled)
        } else {
            let culled = if whole_skin {
                mesh.generate_skinned_mesh_bounds().is_ok()
            } else {
                false
            };
            self.mesh_bytes_added = self
                .mesh_bytes_added
                .saturating_add(kjk_game::vram_pool::mesh_vram_bytes(&mesh));
            (stores.meshes.add(mesh), culled)
        }
    }

    /// One model (`index` in its scene; `is_room` lit as a room) under
    /// `parent` at `transform`: its root, carrying `SceneModel`, and one
    /// entity per node in the model's hierarchy, so bones can move.
    pub fn model(
        &mut self,
        commands: &mut Commands,
        stores: &mut Stores,
        (placed, index, is_room): (&Placed, usize, bool),
        (parent, transform): (Entity, Transform),
    ) -> (Entity, Vec<Entity>) {
        self.dressed = kjk_game::remade::is_shared(&placed.ir.name);
        self.skin_tone = kjk_game::remade::skin_tone(&placed.ir.name);
        self.rest_box = (placed.ir.meshes.iter().any(|mesh| mesh.skin.is_some())
            && !kjk_game::fixed_bounds::root_bone_nodes(&placed.ir).is_empty())
        .then(|| match self.arrived_model(&placed.ir) {
            Some((_, corners)) => corners,
            None => local_bounds(placed),
        })
        .flatten();
        self.owner = (!is_room && index != usize::MAX).then(|| {
            let root = match placed.hook {
                Some((parent, _)) => self.owners.get(&parent).copied().unwrap_or(parent),
                None => index,
            };
            self.owners.insert(index, root);
            root
        });
        let model_root = commands
            .spawn((
                transform,
                Visibility::default(),
                Name::new(placed.ir.name.clone()),
            ))
            .id();
        // A sky box follows the camera (`sky_box`).
        if crate::sky_box::is_sky(&placed.ir.name) {
            commands.entity(model_root).insert(crate::sky_box::SkyBox);
        }
        commands.entity(parent).add_child(model_root);
        let room_merge =
            is_room && self.room.is_some() && kjk_game::render_options::merge_rooms_enabled();
        let prop_merge = !is_room
            && self.merge_prop
            && !self.bakes
            && placed.hook.is_none()
            && placed.ir.supermodel.is_none()
            && !kjk_game::surface::is_weapon_model(&placed.ir.name)
            && kjk_game::render_options::merge_props_enabled()
            && !placed.ir.meshes.iter().any(|mesh| mesh.skin.is_some());
        let prune_nodes = is_room
            && self.room.is_some()
            && !self.room_referenced
            && kjk_game::render_options::prune_room_nodes_enabled()
            && placed.clip.is_none()
            && placed.ir.animations.is_empty()
            && placed.ir.emitters.is_empty()
            && !placed.ir.meshes.iter().any(|mesh| mesh.skin.is_some());
        // Spawned first and parented after: a GLA may list a bone before
        // its parent. Pure-static unreferenced rooms omit intermediate node
        // entities and parent meshes directly to `model_root`.
        let nodes: Vec<Entity> = if prune_nodes {
            self.tally.room_nodes_pruned += placed.ir.nodes.len();
            Vec::new()
        } else {
            let nodes: Vec<Entity> = placed
                .ir
                .nodes
                .iter()
                .map(|node| {
                    let [x, y, z, w] = node.rotation;
                    // No `CellMember`: no system asks a node for its cell, and
                    // most entities of a cell are nodes. They go with the model.
                    let node = commands.spawn((
                        Transform::from_translation(Vec3::from_array(node.translation))
                            .with_rotation(Quat::from_xyzw(x, y, z, w)),
                        Visibility::default(),
                    ));
                    node.id()
                })
                .collect();
            for (node, &entity) in placed.ir.nodes.iter().zip(&nodes) {
                let parent = node
                    .parent
                    .and_then(|parent| nodes.get(parent).copied())
                    .unwrap_or(model_root);
                commands.entity(parent).add_child(entity);
            }
            nodes
        };
        commands.entity(model_root).insert(SceneModel {
            cell: self.render_cell,
            index,
            nodes: nodes.clone(),
        });
        if let Some(face) = kjk_game::face_rig::FaceRig::bind(&placed.ir, &nodes, index) {
            commands.entity(model_root).insert(face);
        }
        if let Some(helpers) = kjk_game::settled::HelperBones::bind(&placed.ir, &nodes) {
            commands.entity(model_root).insert(helpers);
        }
        self.join_cell(commands, model_root);
        if let Some(bones) = self
            .rest_box
            .and_then(|rest| kjk_game::fixed_bounds::root_bones(&placed.ir, &nodes, rest))
        {
            commands.entity(model_root).insert(bones);
        }
        let dressed = kjk_game::remade::of(&placed.ir.name);
        if let Some(joints) = dressed.as_ref().and_then(|body| {
            crate::helper_joints::HelperJoints::new(&body.levels[0].joints, &nodes)
        }) {
            commands.entity(model_root).insert(joints);
        }
        if let Some(arms) = dressed.and_then(|body| {
            kjk_game::arms_out::ArmsSpread::new(&placed.ir.nodes, &nodes, body.arms_out())
        }) {
            arms.put_on(&mut commands.entity(model_root));
        }
        if let Some(clip) = &placed.clip
            && let Some(animator) = animator(placed, clip, &nodes)
        {
            commands.entity(model_root).insert(animator);
            self.tally.animated += 1;
        }
        let dyn_nodes = if room_merge || prop_merge {
            dynamic_nodes(placed, &self.stunt_nodes)
        } else {
            Vec::new()
        };
        let rest_xforms = if room_merge || prop_merge || prune_nodes {
            node_rest_transforms(&placed.ir.nodes)
        } else {
            Vec::new()
        };
        let mut pending_merges: BTreeMap<StaticMergeKey, Vec<PendingStaticPart>> = BTreeMap::new();
        let mut parts = Vec::new();
        // A mod's replacement of the room or the model (`replacement`), drawn
        // only. When an accepted bake supplies synthesized lightmaps for unlit
        // room meshes (`unlit_maps.txt`), those patched meshes already sit on
        // top of any room replacement. A room whose replacement gives its
        // meshes new lightmaps is drawn replaced only under a bake, the one
        // thing that can light them. A room's parts apply only under a bake.
        let unlit = (is_room && self.area.baked)
            .then(|| self.unlit_room_meshes.get(&index).cloned())
            .flatten();
        let replaced = unlit.or_else(|| {
            (self.area_data.as_deref())
                .filter(|area_data| area_data.has_replacements())
                .and_then(|area_data| {
                    let drawn = if self.area.baked {
                        kjk_game::replacement::draw_meshes(area_data, &placed.ir, is_room)
                    } else {
                        kjk_game::replacement::unbaked_meshes(area_data, &placed.ir, is_room)
                    }?;
                    (!is_room
                        || self.area.baked
                        || kjk_game::replacement::new_lightmaps(&placed.ir, &drawn).is_empty())
                    .then_some(drawn)
                })
        });
        let draw: &[asset_odyssey::model::MeshIr] = replaced
            .as_deref()
            .map_or(&placed.ir.meshes, |meshes| meshes.as_slice());
        let mut room_flat_light = if is_room && self.area.baked && !self.area.dark_unlit {
            crate::room_flat_light::light(&placed.ir, draw, self.irs)
        } else {
            Vec::new()
        };
        if self.keep_lit && room_flat_light.iter().any(Option::is_some) {
            self.light_meshes.rooms.insert(
                self.light_model,
                RoomCorners {
                    draw: draw.to_vec(),
                },
            );
        }
        for (part_index, part) in draw.iter().enumerate() {
            // The mesh's baked light, where the bake gave every vertex one.
            // The bake lit the mesh with its long triangles split
            // (`placeable_light::subdivide`), and the game draws it so.
            let light = (self.vertex_light.as_ref())
                .and_then(|light| light.meshes.get(part_index)?.clone())
                .filter(|_| !is_room);
            let divided = light
                .as_ref()
                .map(|_| kjk_game::placeable_light::subdivide(part));
            let light = light.filter(|light| {
                divided
                    .as_ref()
                    .is_some_and(|divided| light.len() == divided.positions.len())
            });
            let part = match (&light, &divided) {
                (Some(_), Some(divided)) => divided,
                _ => part,
            };
            // Whether the part's light comes from the bake, and whether it is
            // a room's light per corner (`BakedLightMeshes`).
            let mut lit = light.as_ref().map(|_| false);
            let light = light.or_else(|| {
                let flat = room_flat_light.get_mut(part_index)?.take();
                lit = flat.as_ref().map(|_| true);
                flat
            });
            self.lit_part = lit.map(|room| (part_index, room));
            self.keep_part = self.keep_lit && lit.is_some();
            let merge = (room_merge || prop_merge).then(|| StaticMerge {
                part_index,
                lit,
                dynamic: &dyn_nodes,
                rest: &rest_xforms,
                room: room_merge,
                buckets: &mut pending_merges,
            });
            for (entity, mesh, material, skinned) in self.mesh(
                commands,
                stores,
                (placed, &placed.ir, part, is_room),
                (model_root, &nodes, &rest_xforms),
                light,
                merge,
            ) {
                // `mesh` forgets `lit_part` when the mesh keeps its own look.
                if let (Some((_, room)), true) = (self.lit_part, self.keep_lit) {
                    self.light_meshes.meshes.push(VertexLitMesh {
                        mesh,
                        model: self.light_model,
                        parts: vec![LitRange {
                            part: part_index,
                            first: 0,
                            corners: None,
                            room,
                        }],
                    });
                }
                parts.push(crate::shadow_tiles::SpawnedPart {
                    part: part_index,
                    entity,
                    mesh,
                    material,
                    skinned,
                });
            }
        }
        // Each bucket is drawn as one mesh in the model root's space, a
        // bucket of one part too. It counts as merged when it holds more.
        for (key, bucket) in pending_merges {
            let Some(first) = bucket.first() else {
                continue;
            };
            let material = first.material.clone();
            // The part number of the bucket's first part. Only the bake
            // (`shadow_tiles::bake`) reads it, and a merged model is never baked.
            let part_index = first.part_index;
            let cacheable = bucket.iter().all(|p| !p.has_vertex_light);
            // Where each part's vertices lie in the merged mesh, for the
            // parts the bake lit (`BakedLightMeshes`).
            let mut first_vertex = 0;
            let mut lit_parts = Vec::new();
            for part in bucket.iter().filter(|_| self.keep_lit) {
                if let Some(room) = part.lit {
                    lit_parts.push(LitRange {
                        part: part.part_index,
                        first: first_vertex,
                        corners: None,
                        room,
                    });
                }
                first_vertex += part.positions.len();
            }
            let merged = merge_static_parts(&bucket, &rest_xforms);
            let (mesh, _) =
                self.add_cached_mesh(stores, merged, first.usage, false, false, cacheable);
            if !lit_parts.is_empty() {
                self.light_meshes.meshes.push(VertexLitMesh {
                    mesh: mesh.id(),
                    model: self.light_model,
                    parts: lit_parts,
                });
            }
            if bucket.len() > 1 {
                let (parts, draws) = match room_merge {
                    true => (
                        &mut self.tally.room_parts_merged,
                        &mut self.tally.room_merged_draws,
                    ),
                    false => (
                        &mut self.tally.prop_parts_merged,
                        &mut self.tally.prop_merged_draws,
                    ),
                };
                *parts += bucket.len();
                *draws += 1;
            }
            let mesh_id = mesh.id();
            let child = commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material.clone()),
                    Transform::IDENTITY,
                ))
                .id();
            self.join_cell(commands, child);
            if let Some(room) = self.room {
                commands.entity(child).insert(room_tag(room));
                if key.ray_room {
                    commands
                        .entity(child)
                        .insert(crate::ray_structures::RayRoom(room));
                    if let Some(slot) = self.ray_slot {
                        commands
                            .entity(child)
                            .insert(crate::ray_structures::RaySlot(slot));
                    }
                    let total_tris: usize = bucket
                        .iter()
                        .filter_map(|p| p.ray_tris.as_ref().map(Vec::len))
                        .sum();
                    if total_tris > 0 {
                        let mut merged_tris = Vec::with_capacity(total_tris);
                        for p in &bucket {
                            if let Some(tris) = &p.ray_tris {
                                merged_tris.extend_from_slice(tris);
                            }
                        }
                        commands
                            .entity(child)
                            .insert(crate::ray_structures::RayTriSurface(Arc::new(merged_tris)));
                    }
                }
            } else if let Some(owner) = self.owner {
                commands.entity(child).insert(owner_tag(owner));
            } else if self.unowned {
                commands
                    .entity(child)
                    .insert(kjk_game::light_probes::Unowned);
            }
            commands.entity(model_root).add_child(child);
            parts.push(crate::shadow_tiles::SpawnedPart {
                part: part_index,
                entity: child,
                mesh: mesh_id,
                material,
                skinned: false,
            });
        }
        // A dressed body also gets the meshes of its smaller models, which
        // are shown farther away (`body_levels`).
        let drawn = Drawn {
            name: &placed.ir.name,
            meshes: draw,
        };
        let mut models = vec![(drawn, parts)];
        let smaller = (self.bakes && self.owner.is_some() && placed.hook.is_none())
            .then(|| crate::body_levels::smaller(placed))
            .flatten();
        // So does a remade weapon (`weapon_levels`). The screens of the menus
        // number their models down from the largest number, and a weapon there
        // stays whole, because no camera of the scene looks at it.
        let in_scene = self.unowned || index < usize::MAX / 2;
        let weapons = match !is_room && in_scene && smaller.is_none() {
            true => crate::weapon_levels::smaller(placed),
            false => Vec::new(),
        };
        for placed in &weapons {
            let at = (model_root, &nodes[..], &rest_xforms[..]);
            let parts = self.hidden(commands, stores, (placed, &placed.ir), at);
            models.push((Drawn::whole(&placed.ir), parts));
        }
        if !weapons.is_empty() {
            let meshes = (models.iter())
                .map(|(_, parts)| parts.iter().map(|part| part.entity).collect())
                .collect();
            commands
                .entity(model_root)
                .insert(crate::weapon_levels::WeaponLevels::new(placed, meshes));
        }
        // A thread cannot keep the smaller models of a weapon, nor the meshes
        // that a mod draws in the place of the model's own.
        let mut kept = match weapons.is_empty() && replaced.is_none() {
            true => self.kept_models(&placed.ir),
            false => None,
        };
        if let Some((body, own)) = &smaller {
            for (level, dressed) in body.levels.iter().enumerate().skip(own + 1) {
                let at = (model_root, &nodes[..], &rest_xforms[..]);
                let parts = self.hidden(commands, stores, (placed, &dressed.ir), at);
                models.push((Drawn::whole(&dressed.ir), parts));
                if let Some(kept) = &mut kept {
                    kept.push(crate::shadow_tiles::KeptModel::Level(body.clone(), level));
                }
            }
            let meshes = (models.iter())
                .map(|(_, parts)| parts.iter().map(|part| (part.part, part.entity)).collect())
                .collect();
            commands
                .entity(model_root)
                .insert(crate::body_levels::BodyLevels::new(
                    (body.clone(), *own),
                    meshes,
                ));
            if *own == 0
                && let Some(swinging) = crate::soft_movement::Swinging::new(body, &nodes)
            {
                commands.entity(model_root).insert(swinging);
            }
        }
        if self.bakes && self.owner.is_some() && self.area.shadowed {
            crate::shadow_tiles::bake(
                commands,
                (stores.meshes, stores.materials),
                (&nodes, model_root),
                &models,
                (self.shared.filter(|_| self.dressed)).map(|shared| &shared.body_shadows),
                kept,
            );
        }
        (model_root, nodes)
    }

    /// The model `ir` for a thread, when it is one of a character that came in
    /// portions.
    fn kept_models(&self, ir: &ModelIr) -> Option<Vec<crate::shadow_tiles::KeptModel>> {
        let (own, _) = self.arrived_model(ir)?;
        Some(vec![crate::shadow_tiles::KeptModel::Own(own)])
    }

    /// The model `ir` and its corners at rest as the reading thread left them,
    /// when it is one of a character that came in portions.
    fn arrived_model(&self, ir: &ModelIr) -> Option<(Arc<ModelIr>, Option<Corners>)> {
        let shared = self.shared.filter(|_| self.arrived)?;
        let arrived = (shared.arrived.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        (arrived.iter())
            .find(|own| own.ir.name == ir.name && own.ir.meshes.len() == ir.meshes.len())
            .map(|own| (own.ir.clone(), own.corners))
    }

    /// The meshes of a smaller model `ir`, hidden, on the nodes of the full
    /// model `placed`.
    fn hidden(
        &mut self,
        commands: &mut Commands,
        stores: &mut Stores,
        (placed, ir): (&Placed, &ModelIr),
        at: (Entity, &[Entity], &[Mat4]),
    ) -> Vec<crate::shadow_tiles::SpawnedPart> {
        let mut parts = Vec::new();
        for (part_index, part) in ir.meshes.iter().enumerate() {
            for (entity, mesh, material, skinned) in
                self.mesh(commands, stores, (placed, ir, part, false), at, None, None)
            {
                commands.entity(entity).insert(Visibility::Hidden);
                parts.push(crate::shadow_tiles::SpawnedPart {
                    part: part_index,
                    entity,
                    mesh,
                    material,
                    skinned,
                });
            }
        }
        parts
    }

    /// A scene's model (`index`, `is_room` lit as a room) where it is
    /// placed: a hooked one (a head, a weapon) hangs under its body's node,
    /// so it follows the body's animation (`spawned`: the node entities of
    /// the scene's models from `first` on, spawned so far); anything else
    /// sits under the scene's `root`.
    pub fn placed(
        &mut self,
        commands: &mut Commands,
        stores: &mut Stores,
        (placed, index, is_room): (&Placed, usize, bool),
        (root, spawned, first): (Entity, &[Vec<Entity>], usize),
    ) -> (Entity, Vec<Entity>) {
        let hooked = placed
            .hook
            .and_then(|(body, node)| spawned.get(body.checked_sub(first)?)?.get(node).copied());
        let transform = match hooked {
            Some(_) => placed
                .hook_local
                .as_ref()
                .map_or(Transform::IDENTITY, |local| {
                    Transform::from_matrix(to_mat4(local))
                }),
            None => Transform::from_matrix(placement(placed)),
        };
        self.model(
            commands,
            stores,
            (placed, index, is_room),
            (hooked.unwrap_or(root), transform),
        )
    }

    /// Lights `specs` as live blades (`LiveBlades`, from its end on), each
    /// from its hilt (`hilt` of its model's index): the first one's index.
    pub fn live_blades(
        &mut self,
        commands: &mut Commands,
        stores: &mut Stores,
        lives: &mut LiveBlades,
        (specs, hilt): (&[kjk_game::viewer::BladeSpec], impl Fn(usize) -> Entity),
    ) -> usize {
        let first = lives.0.len();
        for (n, spec) in specs.iter().enumerate() {
            lives.0.push(LiveBlade::default());
            self.blade(commands, stores, (first + n, spec), hilt(spec.model));
        }
        first
    }

    /// One mesh of a model, hung from its node. Gives each spawned mesh's
    /// entity, mesh asset id, material handle and whether it has a skin (usually
    /// one mesh, or two when a mixed head+body skinned mesh is split for
    /// first-person hiding).
    fn mesh(
        &mut self,
        commands: &mut Commands,
        stores: &mut Stores,
        (placed, ir, part, is_room): (&Placed, &ModelIr, &asset_odyssey::model::MeshIr, bool),
        (model_root, nodes, rest_xforms): (Entity, &[Entity], &[Mat4]),
        light: Option<Vec<[f32; 3]>>,
        merge: Option<StaticMerge>,
    ) -> Vec<(Entity, AssetId<Mesh>, Handle<OdysseyMaterial>, bool)> {
        let tally = &mut self.tally;
        let textures = &self.textures;
        let usage = match self.keep_part {
            true => RenderAssetUsages::default(),
            false => mesh_usage(placed, part, self.bakes),
        };
        let texture = part
            .texture
            .as_deref()
            .and_then(|name| textures.get_key_value(name).map(|(name, _)| *name));
        let lightmap = part
            .lightmap
            .as_deref()
            .and_then(|name| textures.get_key_value(name).map(|(name, _)| *name))
            .filter(|_| part.uv2.len() == part.positions.len());
        if lightmap.is_some() {
            tally.lightmapped += 1;
        }
        let lightmap_loaded = part
            .lightmap
            .as_deref()
            .is_some_and(|name| textures.contains_key(name));
        if !kjk_game::surface::mesh_drawn(
            (is_room, part.shadow),
            (part.texture.is_some(), texture.is_some()),
            (part.lightmap.is_some(), lightmap_loaded),
        ) {
            tally.hidden += 1;
            return Vec::new();
        }
        let (kind, soft_hair, flesh, solid) =
            texture.map_or((SurfaceKind::Plain, false, false, false), |name| {
                let look = self.maps.look_of(name, self.irs);
                (
                    look.kind(),
                    look.hair_soft > 0.5,
                    look.is_flesh(),
                    look.has_gaps_in_alpha(),
                )
            });
        // The alpha of such a texture holds distances, so the texture has no
        // alpha to draw by.
        let solid = texture
            .filter(|_| solid)
            .and_then(|name| self.irs.get(name))
            .map(|texture| TextureFacts {
                alpha: false,
                all_transparent: false,
                binary_alpha: false,
                ..texture.facts.clone()
            });
        let facts_of = |name: Option<&str>| {
            let name = name?;
            match &solid {
                Some(facts) if texture.is_some_and(|own| own.eq_ignore_ascii_case(name)) => {
                    Some(facts)
                }
                _ => self.irs.get(name).map(|texture| &texture.facts),
            }
        };
        // The object's own env map (a creature's body and head,
        // `creature::EnvMap`) is drawn as one its diffuse's TXI names, where
        // that names none: KOTOR's executable draws a mesh env-mapped when
        // its texture or its object has one, the texture's alpha then the
        // env map's mask. An all-transparent texture (`all_transparent`), a
        // texture whose TXI explicitly declares `blending punchthrough` (hair
        // cards, fur, alpha-cut fringe), or a mesh requesting smooth alpha
        // blending via `transparency_hint > 1` (feathered eyelashes,
        // eye-socket AO) keeps no fallback env map so creature alpha surfaces
        // are not hijacked into `OpaqueEnvMasked` in areas with a
        // `DefaultEnvMap`.
        let own = (facts_of(part.texture.as_deref()))
            .filter(|facts| allows_worn_envmap(facts, part.transparency_hint))
            // The alpha of hair and of the wet line is coverage too.
            .filter(|_| {
                matches!(
                    kind,
                    SurfaceKind::Plain | SurfaceKind::Eye | SurfaceKind::Fine
                )
            })
            .zip(
                kjk_game::viewer::WornEnvMap::name(placed.envmap.as_ref())
                    .filter(|name| self.irs.contains_key(*name)),
            )
            .map(|(facts, name)| TextureFacts {
                envmap: Some(name.clone()),
                ..facts.clone()
            });
        let diffuse = own.as_ref().or(facts_of(part.texture.as_deref()));
        let facts: Vec<_> = [diffuse, facts_of(part.lightmap.as_deref())]
            .into_iter()
            .flatten()
            .collect();
        let shore_water = kjk_game::surface::is_shore_water(part.texture.as_deref(), diffuse);
        let surface_at = |alpha: f32, enhanced: bool, fading: bool| {
            // A surface of a kind of its own is always drawn one way. One
            // that fades is drawn as any other mesh that fades.
            match kind {
                SurfaceKind::WetLine => return Surface::Blend,
                SurfaceKind::Eye if alpha >= 1.0 => return Surface::Opaque,
                SurfaceKind::Hair if soft_hair => return Surface::Blend,
                SurfaceKind::Hair if alpha >= 1.0 => return Surface::Cutout,
                _ => {}
            }
            let base = kjk_game::surface::weapon_surface(
                kjk_game::surface::surface_for_lighting(
                    (part.transparency_hint, part.skin.is_some()),
                    alpha,
                    (diffuse, &facts),
                    enhanced,
                ),
                &facts,
                kjk_game::surface::is_weapon_model(&ir.name),
            );
            let worn = kjk_game::surface::worn_surface(
                base,
                &facts,
                placed.envmap.is_some(),
                part.transparency_hint,
            );
            // A shore-water overlay (such as Telos's `tel_sand02`) needs alpha
            // blending under Enhanced lighting so its dry-beach edge can fade
            // smoothly even when a texture mod supplies an opaque replacement,
            // and must never be promoted to a hard binary cutout.
            if enhanced && shore_water {
                if worn == Surface::Opaque {
                    Surface::OpaqueAlpha
                } else {
                    worn
                }
            } else {
                promoted_surface(
                    worn,
                    (
                        part.transparency_hint,
                        part.skin.is_some(),
                        alpha,
                        fading,
                        enhanced,
                    ),
                    diffuse,
                )
            }
        };
        let classic_surface = surface_at(part.alpha, false, false);
        let enhanced_surface = surface_at(part.alpha, true, false);
        let surface = if self.enhanced {
            enhanced_surface
        } else {
            classic_surface
        };
        // Water draws its bump map where the diffuse would be
        // (`OdysseyMaterial::water`), when its env map is a cube that loaded.
        let water_for = |enhanced: bool| {
            kjk_game::surface::water_for_lighting(diffuse, enhanced)
                .filter(|_| {
                    let envmap = diffuse.and_then(|facts| facts.envmap.as_deref());
                    envmap
                        .and_then(|name| self.irs.get(name))
                        .is_some_and(TextureIr::is_cube)
                })
                .map(|(alpha, bump)| {
                    let bump = textures.get_key_value(bump).map(|(name, _)| *name);
                    (alpha, bump)
                })
        };
        let classic_water = water_for(false);
        let enhanced_water = water_for(true);
        let water = if self.enhanced {
            enhanced_water
        } else {
            classic_water
        };
        let mode_swapped_water = classic_water.is_some() && enhanced_water.is_none();
        // A mesh blended by its own alpha alone is drawn with this surface
        // once a clip keys its alpha up to 1 (`OdysseyMaterial::whole_as`).
        // Pass `fading = true` so fading meshes never promote `whole` to `Cutout`
        // and jump when reaching `alpha = 1.0`.
        let whole = (part.alpha < 1.0)
            .then(|| surface_at(1.0, self.enhanced, true))
            .filter(|whole| whole.is_opaque());
        // Its back faces are culled, as reone and xoreos draw every KOTOR
        // mesh; a decal's are drawn (a textured window or grate seen from
        // both sides, a JA shader's `cull none`), and a mesh whose textures
        // say nothing is drawn from both sides. Hair is seen from both sides of
        // its cards.
        // The smallest model of a remade garment has plates without an inner
        // side, so it is seen from both sides too.
        let open_garment = ir.name.contains("_lod2") && ir.nodes[part.node].name.starts_with("of_");
        let culled = kind != SurfaceKind::Hair
            && !open_garment
            && !facts.iter().all(|facts| facts.decal || facts.two_sided);
        // A model hung under a room's reference node (a palm tree, a shrub,
        // a vine) is an object of its own in the games, lit as a placeable
        // is lit: by the area's ambient light and its lamps.
        // A mesh without a lightmap under the room's own animated node is an
        // object too. That node is the child named after the room's model
        // with an "a" added, and a room's palm trees and fountain water hang
        // under it.
        let lit_as_object = part.referenced || (lightmap.is_none() && ir.in_room_object(part));
        let hung = is_room && lit_as_object;
        // A room's own mesh without a lightmap that has a self-illumination
        // is lit as the games light their rooms (`Lighting::room_flat`).
        let room_flat = self.room.is_some() && !lit_as_object && lightmap.is_none();
        // Under the fitted lights' trial a room's lamp that the files do
        // not set to glow glows by how lit its stored lightmap shows it.
        // Synthesized unlit room lightmaps have no vanilla stored lightmap.
        let switched = if is_room {
            crate::fitted_lights::switched_on(part, self.area.fitted, || {
                let name = part.lightmap.as_deref()?;
                if self.unlit_lightmaps.contains(&name.to_ascii_lowercase()) {
                    return None;
                }
                kjk_game::viewer::stored_or_drawn(self.stored, self.irs, name).cloned()
            })
        } else {
            0.0
        };
        let own_glow = kjk_game::surface::decal_glow(part.self_illum, diffuse);
        // In a room, `light` is the bake's light that `room_flat_light`
        // found for a mesh without a lightmap. A mesh that has a look of its
        // own keeps it instead (`room_flat_light::takes_light`). A mesh that
        // takes the light shows it in place of its dim grey glow, which
        // would only add to it.
        let light = light.filter(|_| {
            !is_room
                || crate::room_flat_light::takes_light(
                    own_glow,
                    switched > 0.0,
                    [classic_surface, enhanced_surface]
                        .iter()
                        .any(|surface| matches!(surface, Surface::BlendVertex | Surface::Lighten)),
                )
        });
        // A room's mesh that keeps its own look keeps it under every bake.
        if is_room
            && light.is_none()
            && let Some((part, true)) = self.lit_part.take()
        {
            self.light_meshes.refused.insert((self.light_model, part));
        }
        let flat_lit = is_room && light.is_some();
        let tint = kjk_game::surface::garment_tint(&placed.ir.nodes[part.node].name, part.diffuse);
        let skin_tone = self.skin_tone.filter(|_| tint.is_none());
        let lighting = Lighting {
            self_illum: if switched > 0.0 {
                [switched * crate::fitted_lights::SWITCHED_GLOW; 3]
            } else if flat_lit {
                [0.0; 3]
            } else {
                own_glow
            },
            ambient: part.ambient,
            diffuse: if tint.is_some() {
                [1.0; 3]
            } else {
                part.diffuse
            },
            alpha: part.alpha,
            // A room is static, and so is a room's own mesh without a
            // lightmap. A model hung under it moves as an object would.
            is_static: (placed.is_static && !hung) || room_flat,
            // A room's untextured mesh is lit in its material's colours, as
            // the executable's flat path lights it. Drawn unlit as the rest
            // of a room, it would show plain white.
            is_room: is_room && !hung && !facts.is_empty(),
            room_flat,
            fogged: ir.affected_by_fog,
        };
        // The env map named by any of the mesh's textures (xoreos takes
        // the last one that names one): a cube map, else a flat texture
        // sphere-mapped (`sphere_envmap`).
        let envmap_name = facts
            .iter()
            .rev()
            .find_map(|facts| facts.envmap.as_deref())
            .and_then(|name| {
                if name.eq_ignore_ascii_case("default") {
                    self.default_envmap
                } else {
                    Some(name)
                }
            });
        let envmap = envmap_name.and_then(|name| self.irs.get_key_value(name));
        let sphere = envmap.is_some_and(|(_, texture)| !texture.is_cube());
        let envmap = envmap.map(|(name, _)| name.as_str());
        let envmap_kind = match (envmap_name, sphere) {
            (None, _) => None,
            (Some(_), _) if envmap.is_none() => Some("missing"),
            (Some(_), true) => Some("sphere"),
            (Some(_), false) => Some("cube"),
        };
        if let Some(kind) = envmap_kind {
            *tally.envmaps.entry(kind).or_insert(0) += 1;
        }
        *tally.surfaces.entry(surface.name()).or_insert(0) += 1;
        if surface == Surface::Additive && part.transparency_hint == 0 {
            tally.additive_without_hint += 1;
        }
        let area = self.area;
        // A mesh with baked light draws with a material of its own, which
        // reads the light from its vertex colours.
        let mut bits = Lighting {
            // Garments of two colours take two materials, and so does the skin
            // of two persons.
            diffuse: skin_tone.unwrap_or(part.diffuse),
            ..lighting
        }
        .bits();
        bits[10] |= u32::from(light.is_some()) << 4;
        // A prop's glow that stands in for the room's light
        // (`Placed::room_glow`) takes a material of its own too.
        bits[10] |= u32::from(placed.room_glow) << 6;
        let enhanced_cutout_can_rescale = enhanced_surface == Surface::Cutout
            && kjk_game::render_options::alpha_mip_coverage_enabled()
            && texture
                .and_then(|name| self.irs.get(name))
                .is_some_and(TextureIr::can_rescale_alpha_mips);
        let needs_mode_swap = mode_swapped_water
            || classic_surface != enhanced_surface
            || enhanced_cutout_can_rescale;
        let classic_diff_override = (classic_surface != surface).then_some(classic_surface);
        let mut new_mode_swapped: Option<(
            Handle<OdysseyMaterial>,
            OdysseyMaterial,
            OdysseyMaterial,
        )> = None;
        if self.enhanced
            && (surface == Surface::Cutout || whole == Some(Surface::Cutout))
            && let Some(name) = texture
        {
            self.cutouts.use_texture(name, (self.irs, self.shared));
        }
        let material = self
            .cache
            .entry((
                texture,
                lightmap,
                surface,
                classic_diff_override,
                envmap,
                bits,
                part.uv_scroll.map(|dir| dir.map(f32::to_bits)),
                culled,
                whole,
            ))
            .or_insert_with(|| {
                let handle = |name: Option<&str>| name.and_then(|name| textures.get(name).cloned());
                let cutout_diffuse = texture.and_then(|name| {
                    self.cutouts
                        .images
                        .get(name)
                        .map(|(cut_handle, _)| cut_handle.clone())
                });
                // A missing diffuse leaves its texture stage empty, so the
                // lightmap alone shows (xoreos).
                let opaque = facts_of(texture).is_some_and(|facts| !facts.alpha);
                let made_with = |surface: Surface,
                                 water_opt: Option<(f32, Option<&str>)>,
                                 enhanced: bool| {
                    let linear_lightmap = lightmap
                        .and_then(|name| self.irs.get(name))
                        .is_some_and(|texture| texture.encoding == Encoding::Rgba16Float);
                    let (bump_handle, bump_is_normal, bump_scale) = if water_opt.is_none() {
                        let scale = diffuse.and_then(|facts| facts.bump_scale);
                        if let Some((normal_handle, normal_ir)) = texture.and_then(|name| {
                            let companion = kjk_game::material_maps::companion_key(name, "_n");
                            Some((
                                textures.get(companion.as_str()).cloned()?,
                                self.irs.get(companion.as_str()),
                            ))
                        }) {
                            let bump_scale = scale
                                .or_else(|| normal_ir.and_then(|ir| ir.facts.bump_scale))
                                .unwrap_or(1.0);
                            (Some(normal_handle), true, bump_scale)
                        } else if let Some(bump_name) =
                            diffuse.and_then(|facts| facts.bumpmap.as_deref())
                        {
                            let bump_handle = textures.get(bump_name).cloned();
                            let bump_ir = self.irs.get(bump_name);
                            let is_normal = bump_ir
                                .is_some_and(asset_odyssey::texture::looks_like_tangent_normal_map);
                            let bump_scale = scale
                                .or_else(|| bump_ir.and_then(|ir| ir.facts.bump_scale))
                                .unwrap_or(1.0);
                            (bump_handle, is_normal, bump_scale)
                        } else {
                            (None, false, 1.0)
                        }
                    } else {
                        (None, false, 1.0)
                    };
                    let rm_handle = if water_opt.is_none() {
                        texture.and_then(|name| {
                            let companion = kjk_game::material_maps::companion_key(name, "_rm");
                            textures.get(companion.as_str()).cloned()
                        })
                    } else {
                        None
                    };
                    let dir_handle = lightmap.and_then(|name| {
                        let companion = format!("{name}{}", kjk_game::viewer::DIR_LIGHTMAP_SUFFIX);
                        textures.get(companion.as_str()).cloned()
                    });
                    // Water, including the opaque water and the shore that
                    // modern water draws, has its own surface and none of the
                    // maps. A surface whose texels' alpha cuts holes in it
                    // takes no height map: the depth prepass cuts the holes
                    // where the texture lies, not where the height map
                    // shifts it. A mesh that fades and whose animation
                    // brings its alpha back to 1 is drawn whole with the
                    // same maps, so its whole surface counts too.
                    let any_water = water_opt.is_some()
                        || kjk_game::surface::is_opaque_water(texture, diffuse)
                        || kjk_game::surface::is_shore_water(texture, diffuse);
                    let keyed_whole = (part.alpha < 1.0).then(|| surface_at(1.0, enhanced, true));
                    let holes = !opaque
                        && [Some(surface), whole, keyed_whole]
                            .into_iter()
                            .flatten()
                            .any(|surface| {
                                matches!(surface, Surface::Cutout | Surface::OpaqueAlpha)
                            });
                    let maps = texture.filter(|_| !any_water).and_then(|name| {
                        self.maps.of(
                            name,
                            rm_handle.is_some(),
                            !holes,
                            |companion| textures.get(companion).cloned(),
                            self.irs,
                        )
                    });
                    let maps = maps.map(|mut maps| {
                        let own = &mut maps.params.tone;
                        if let Some(tone) = skin_tone.filter(|_| own.x > 0.0) {
                            *own = Vec3::from_array(tone).extend(own.w);
                        }
                        maps
                    });
                    let diffuse_handle = if enhanced && surface == Surface::Cutout {
                        cutout_diffuse.clone().or_else(|| handle(texture))
                    } else {
                        handle(texture)
                    };
                    OdysseyMaterial::new(
                        tint.map_or(Vec4::ONE, |[r, g, b]| Vec4::new(r, g, b, 1.0)),
                        diffuse_handle,
                        handle(lightmap),
                        handle(envmap.filter(|_| !sphere)),
                        surface,
                        &lighting,
                        &area,
                    )
                    .sphere_envmap(handle(envmap.filter(|_| sphere)))
                    .opaque_texture(opaque)
                    .linear_lightmap(linear_lightmap)
                    .bump_map(bump_handle, bump_is_normal, bump_scale)
                    .weather(weather_of(
                        kjk_game::look_file::Look::area(self.look.as_deref()),
                        is_room,
                        water_opt.is_none(),
                        rm_handle.is_some(),
                    ))
                    .pbr_rm(rm_handle)
                    .maps(maps)
                    .dir_lightmap(dir_handle)
                    .water_if(water_opt.map(|(alpha, bump)| (handle(bump), alpha)))
                    .opaque_water(
                        water_opt.is_none() && kjk_game::surface::is_opaque_water(texture, diffuse),
                    )
                    .shore_water(
                        water_opt.is_none() && kjk_game::surface::is_shore_water(texture, diffuse),
                    )
                    .lamp_texels(switched > 0.0)
                    .vertex_light(light.is_some())
                    .room_glow(placed.room_glow)
                    .culled(culled)
                    .of_room(is_room)
                    .ranked(match (is_room, surface) {
                        (true, Surface::OpaqueAlpha) => texture
                            .and_then(|name| self.irs.get(name))
                            .map_or(0.0, |texture| 1.0 - texture.sort_key().clamp(0.0, 1.0)),
                        (false, Surface::OpaqueAlpha) => {
                            let key = texture
                                .and_then(|name| self.irs.get(name))
                                .map_or(1.0, |texture| texture.sort_key());
                            if key == asset_odyssey::texture::ON_THE_FLOOR {
                                crate::material::FLOOR_RANK
                            } else {
                                crate::material::OBJECTS_RANK
                            }
                        }
                        _ => 0.0,
                    })
                };
                let build_variant = |enhanced: bool| {
                    let surf = surface_at(part.alpha, enhanced, false);
                    let w = if enhanced {
                        enhanced_water
                    } else {
                        classic_water
                    };
                    let w_whole = (part.alpha < 1.0)
                        .then(|| surface_at(1.0, enhanced, true))
                        .filter(|whole| whole.is_opaque());
                    match w_whole {
                        Some(whole) => {
                            made_with(surf, w, enhanced).whole_as(&made_with(whole, w, enhanced))
                        }
                        None => made_with(surf, w, enhanced),
                    }
                };
                if needs_mode_swap {
                    let mut classic_mat = build_variant(false);
                    let mut enhanced_mat = build_variant(true);
                    if enhanced_cutout_can_rescale {
                        if self.enhanced {
                            classic_mat.base = None;
                        } else {
                            enhanced_mat.base = None;
                        }
                    }
                    let active = if self.enhanced {
                        enhanced_mat.clone()
                    } else {
                        classic_mat.clone()
                    };
                    let mat_handle = stores.materials.add(active);
                    new_mode_swapped = Some((mat_handle.clone(), classic_mat, enhanced_mat));
                    mat_handle
                } else {
                    let material = match whole {
                        Some(whole) => made_with(surface, water, self.enhanced)
                            .whole_as(&made_with(whole, water, self.enhanced)),
                        None => made_with(surface, water, self.enhanced),
                    };
                    stores.materials.add(material)
                }
            })
            .clone();
        let active_cutout_fb = (self.enhanced && surface == Surface::Cutout)
            .then(|| texture.and_then(|name| self.cutouts.images.get(name)?.1.clone()))
            .flatten();
        if let Some((mat_handle, classic_mat, enhanced_mat)) = new_mode_swapped {
            let classic_flipbook = if enhanced_cutout_can_rescale && self.enhanced {
                None
            } else {
                classic_water
                    .and_then(|(_, bump)| bump)
                    .or(texture)
                    .and_then(|name| self.frames.get(name))
                    .cloned()
            };
            let enhanced_flipbook = if enhanced_cutout_can_rescale && !self.enhanced {
                None
            } else {
                active_cutout_fb
                    .clone()
                    .or_else(|| texture.and_then(|name| self.frames.get(name)).cloned())
            };
            let rescaled_diffuse = if enhanced_cutout_can_rescale {
                texture.map(|name| {
                    let fallback = match self.in_scene_textures {
                        true => None,
                        false => self.cutouts.stock_texture(name, (self.irs, self.shared)),
                    };
                    (name.to_string(), fallback)
                })
            } else {
                None
            };
            self.mode_swapped.push(ModeSwapped {
                cell: self.render_cell,
                id: mat_handle.id(),
                classic: classic_mat,
                enhanced: enhanced_mat,
                classic_flipbook,
                enhanced_flipbook,
                rescaled_diffuse,
                water: mode_swapped_water,
            });
        }
        let shown = match water {
            Some((_, bump)) => bump,
            None => texture,
        };
        if !self
            .flipbooks
            .iter()
            .any(|(handle, _, _)| *handle == material)
        {
            if let Some((handles, fps)) = active_cutout_fb {
                self.flipbooks.push((material.clone(), handles, fps));
            } else if let Some((handles, fps)) = shown.and_then(|name| self.frames.get(name)) {
                self.flipbooks
                    .push((material.clone(), handles.clone(), *fps));
            }
        }
        if let Some(dir) = part.uv_scroll
            && !self.scrolling.iter().any(|(handle, _)| *handle == material)
        {
            self.scrolling
                .push((material.clone(), Vec2::from_array(dir)));
        }
        let skinned = kjk_game::arrival::skin_of(part);
        if let Some(merge) = merge
            && kind == SurfaceKind::Plain
            && !merge.dynamic.get(part.node).copied().unwrap_or(true)
            && skinned.is_none()
            && part.dangly.is_none()
            && whole.is_none()
            && part.alpha >= 1.0
            && water.is_none()
            && !mode_swapped_water
            && material::writes_depth(surface)
            && surface != Surface::OpaqueAlpha
            && !part.positions.is_empty()
            && !part.indices.is_empty()
        {
            let count = part.positions.len();
            let cell_xy = if merge.room {
                let cell_m = kjk_game::render_options::merge_cell_meters();
                if cell_m > 0.0 {
                    let m = merge.rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
                    let mut sum = Vec3::ZERO;
                    for &p in &part.positions {
                        sum += m.transform_point3(Vec3::from_array(p));
                    }
                    let c = sum / count as f32;
                    ((c.x / cell_m).floor() as i32, (c.y / cell_m).floor() as i32)
                } else {
                    (0, 0)
                }
            } else {
                (0, 0)
            };
            let has_normals = part.normals.len() == count;
            let ray_room = self.room.is_some() && self.walled && surface != Surface::Cutout;
            let colors = if let Some(light) = &light {
                tally.vertex_lit += 1;
                light.iter().map(|[r, g, b]| [*r, *g, *b, 1.0]).collect()
            } else {
                vec![[1.0f32; 4]; count]
            };
            let key = StaticMergeKey {
                material: material.id(),
                has_normals,
                ray_room,
                usage_bits: usage.bits(),
                cell_xy,
            };
            let ray_tris = if ray_room {
                let small = texture.and_then(|name| {
                    self.small_tex
                        .entry(name)
                        .or_insert_with(|| self.irs.get(name).and_then(SmallTex::from_ir))
                        .as_ref()
                });
                let xform = merge.rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
                Some(build_ray_tris(
                    &part.positions,
                    &part.uv1,
                    &part.indices,
                    xform,
                    small,
                    lighting.self_illum,
                    part.diffuse,
                    switched > 0.0,
                ))
            } else {
                None
            };
            merge
                .buckets
                .entry(key)
                .or_default()
                .push(PendingStaticPart {
                    part_index: merge.part_index,
                    lit: merge.lit.filter(|_| light.is_some()),
                    node: part.node,
                    material: material.clone(),
                    usage,
                    has_vertex_light: light.is_some(),
                    positions: part.positions.clone(),
                    normals: has_normals.then(|| part.normals.clone()),
                    uv1: if part.uv1.len() == count {
                        part.uv1.clone()
                    } else {
                        vec![[0.0f32; 2]; count]
                    },
                    uv2: if lightmap.is_some() {
                        part.uv2.clone()
                    } else {
                        vec![[0.0f32; 2]; count]
                    },
                    colors,
                    indices: part.indices.clone(),
                    ray_tris,
                });
            if self.area.shadowed && !is_room && surface.is_opaque() {
                self.solid = true;
            }
            tally.drawn += 1;
            return Vec::new();
        }
        // A room's see-through surfaces are sorted among everything else
        // see-through by where each piece of them stands, not by the middle
        // of the whole mesh: one mesh carries every light panel of a room's
        // walls, and its middle, nearer than a console in front of a panel,
        // drew the panel over the console's screen (153har). A skinned or
        // dangly mesh stays whole: its pieces would lose the bones.
        if is_room && !material::writes_depth(surface) && part.dangly.is_none() && skinned.is_none()
        {
            let pieces = see_through_pieces(&part.positions, &part.indices);
            if pieces.len() > 1 {
                let (parent_entity, local_xform) =
                    node_parent(model_root, nodes, rest_xforms, part.node);
                for piece in &pieces {
                    let mut mesh = odyssey_mesh(part, usage, lightmap.is_some(), Some(piece));
                    if let Some(light) = &light {
                        // The piece's vertices, in the order `odyssey_mesh`
                        // numbers them.
                        let mut seen = std::collections::BTreeSet::new();
                        let colours: Vec<[f32; 4]> = (piece.iter())
                            .filter(|&&corner| seen.insert(corner))
                            .map(|&corner| {
                                light
                                    .get(corner as usize)
                                    .map_or([1.0; 4], |[r, g, b]| [*r, *g, *b, 1.0])
                            })
                            .collect();
                        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
                    }
                    let mesh = stores.meshes.add(mesh);
                    if let (Some(_), Some((part, room)), true) =
                        (&light, self.lit_part, self.keep_lit)
                    {
                        let mut seen = std::collections::BTreeSet::new();
                        let corners: Vec<u32> = piece
                            .iter()
                            .copied()
                            .filter(|&corner| seen.insert(corner))
                            .collect();
                        self.light_meshes.meshes.push(VertexLitMesh {
                            mesh: mesh.id(),
                            model: self.light_model,
                            parts: vec![LitRange {
                                part,
                                first: 0,
                                corners: Some(corners),
                                room,
                            }],
                        });
                    }
                    let child = commands
                        .spawn((Mesh3d(mesh), MeshMaterial3d(material.clone()), local_xform))
                        .id();
                    if let Some(room) = self.room {
                        commands.entity(child).insert(room_tag(room));
                    }
                    commands.entity(parent_entity).add_child(child);
                }
                tally.drawn += 1;
                tally.vertex_lit += usize::from(light.is_some());
                tally.split[0] += 1;
                tally.split[1] += pieces.len();
                return Vec::new();
            }
        }
        // A full-body disguise/creature whose torso and head/mask share one
        // skinned mesh (e.g. K1 `n_tusken`, `n_darthrevan`, TSL `p_mandalorebb`)
        // is split into a body sub-mesh and a head sub-mesh so first-person
        // hiding can move only the head/mask triangles to `UNSEEN` while
        // keeping the torso visible looking down and the full shadow intact.
        // Hung models (such as heads hung on `headhook`) are hidden as a whole
        // in first-person (`first_person`), so splitting their skinned meshes
        // (e.g. Twi'lek `*hair*` lekku) is unnecessary and would duplicate the
        // mesh across two entities.
        let split_head = (!is_room && placed.hook.is_none() && skinned.is_some())
            .then(|| kjk_game::first_person::split_mixed_head_mesh(ir, part))
            .flatten();
        // Another character may wear the same body. Its name then tells what the
        // mesh holds, and the mesh need not be built again.
        let purpose = kjk_game::arrival::Purpose {
            usage,
            lightmapped: lightmap.is_some(),
            flesh,
            kind,
        };
        let made = ir.name.contains(asset_odyssey::model::MADE);
        let shelf = (self.shared)
            .filter(|_| {
                (made && self.dressed || self.arrived && skinned.is_some())
                    && (split_head.is_none() && light.is_none() && part.dangly.is_none())
            })
            .map(|shared| {
                let key = kjk_game::arrival::key(ir, part, purpose);
                (&shared.body_meshes, key)
            });
        let ready = shelf.and_then(|(shelf, key)| shelf.find(&key, stores.meshes));
        let mut base_mesh = match ready {
            Some(_) => Mesh::new(PrimitiveTopology::TriangleList, usage),
            None => kjk_game::arrival::mesh_of(ir, part, purpose),
        };
        if let Some(light) = &light {
            let colours: Vec<[f32; 4]> = light.iter().map(|[r, g, b]| [*r, *g, *b, 1.0]).collect();
            base_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
            tally.vertex_lit += 1;
        }
        let mut whole_skin = false;
        if let Some(skin) = skinned {
            // A mesh that is there already and has bounds for its bones has a
            // whole skin (`arrival::Cargo`).
            whole_skin = (ready.as_ref()).is_some_and(|(_, culled)| *culled)
                || kjk_game::arrival::is_whole(skin);
            tally.skinned_meshes += 1;
            let unweighted = match whole_skin {
                true => 0,
                false => (skin.vertex_weights.iter())
                    .filter(|w| w.iter().sum::<f32>() < 0.5)
                    .count(),
            };
            if unweighted > 0 {
                tally.unweighted_skins.push(format!(
                    "{}/{}: {unweighted} of {}",
                    ir.name,
                    ir.nodes[part.node].name,
                    skin.vertex_weights.len()
                ));
            }
        }
        let shared_binds = skinned.map(|skin| {
            let binds: Vec<Mat4> = skin.inverse_binds.iter().map(to_mat4).collect();
            stores
                .bindposes
                .add(SkinnedMeshInverseBindposes::from(binds))
        });
        let sub_meshes: Vec<(Mesh, bool)> = match split_head {
            Some((body_indices, head_indices)) => {
                let mut body_mesh = base_mesh.clone();
                body_mesh.insert_indices(Indices::U32(body_indices));
                let mut head_mesh = base_mesh;
                head_mesh.insert_indices(Indices::U32(head_indices));
                vec![(body_mesh, false), (head_mesh, true)]
            }
            None => vec![(base_mesh, false)],
        };
        let mut out = Vec::with_capacity(sub_meshes.len());
        let cacheable_base = part.dangly.is_none() && light.is_none();
        for (mut mesh, is_split_head) in sub_meshes {
            // A skinned danglymesh is left at rest, since the dangly shaders do not
            // skin. The model reader never makes one (`fmt_odyssey::mdl::NODE_TYPES`).
            let mut slotted = match &mut stores.sway {
                Sway::Now(slots) if part.dangly.is_some() && skinned.is_none() => {
                    kjk_game::dangly::slot(&mut mesh, slots)
                }
                _ => None,
            };
            let (mesh, culled) = if let Some(ready) = &ready {
                self.tally.mesh_cache_hits += 1;
                ready.clone()
            } else {
                let made = self.add_cached_mesh(
                    stores,
                    mesh,
                    usage,
                    whole_skin,
                    is_split_head,
                    cacheable_base && slotted.is_none(),
                );
                if let Some((shelf, key)) = shelf {
                    shelf.remember(key, (made.0.id(), made.1), stores.meshes);
                }
                made
            };
            if let (Sway::Now(slots), Some(slotted)) = (&mut stores.sway, &mut slotted) {
                slots.hold(mesh.id(), slotted);
            }
            let spawned = (mesh.id(), material.clone());
            let (parent_entity, local_xform) =
                node_parent(model_root, nodes, rest_xforms, part.node);
            let child = commands
                .spawn((Mesh3d(mesh), MeshMaterial3d(material.clone()), local_xform))
                .id();
            self.join_cell(commands, child);
            if kind == SurfaceKind::Hair {
                commands
                    .entity(child)
                    .insert(crate::hair_show::HairMesh::new(soft_hair));
                if !soft_hair {
                    commands
                        .entity(child)
                        .insert(kjk_game::prepasses::NeedsDepthPrepass);
                }
            }
            if is_split_head {
                commands
                    .entity(child)
                    .insert(kjk_game::first_person::SplitHeadMesh);
            }
            if let Some(room) = self.room {
                commands.entity(child).insert(room_tag(room));
                // A solid room mesh stops a fight's light under Ultra. A mesh
                // cut by a texture (a grate, a fence, leaves) is left out, as
                // a ray cannot read the texture and would be stopped by the
                // whole mesh. A mesh that a skin or its dangles move is left
                // out, as its structure would not follow it.
                if self.walled
                    && material::writes_depth(surface)
                    && surface != Surface::Cutout
                    && skinned.is_none()
                    && part.dangly.is_none()
                {
                    commands
                        .entity(child)
                        .insert(crate::ray_structures::RayRoom(room));
                    if let Some(slot) = self.ray_slot {
                        commands
                            .entity(child)
                            .insert(crate::ray_structures::RaySlot(slot));
                    }
                    let small = texture.and_then(|name| {
                        self.small_tex
                            .entry(name)
                            .or_insert_with(|| self.irs.get(name).and_then(SmallTex::from_ir))
                            .as_ref()
                    });
                    let tris = build_ray_tris(
                        &part.positions,
                        &part.uv1,
                        &part.indices,
                        Mat4::IDENTITY,
                        small,
                        lighting.self_illum,
                        part.diffuse,
                        switched > 0.0,
                    );
                    if !tris.is_empty() {
                        commands
                            .entity(child)
                            .insert(crate::ray_structures::RayTriSurface(Arc::new(tris)));
                    }
                }
            } else if let Some(owner) = self.owner {
                commands.entity(child).insert(owner_tag(owner));
            } else if self.unowned {
                commands
                    .entity(child)
                    .insert(kjk_game::light_probes::Unowned);
            }
            if let Some(dangly) = &part.dangly {
                if let Some(slotted) = slotted {
                    commands
                        .entity(child)
                        .insert(kjk_game::dangly::Dangly::new(dangly, slotted));
                } else if let Sway::Later(late) = &mut stores.sway
                    && skinned.is_none()
                {
                    late.push(LateSway {
                        mesh: spawned.0,
                        entity: child,
                        dangly: dangly.clone(),
                    });
                }
                if skinned.is_none()
                    && let Some(bounds) = kjk_game::fixed_bounds::dangly(part)
                {
                    commands
                        .entity(child)
                        .insert((bounds, bevy::camera::visibility::NoAutoAabb));
                }
                self.tally.dangly += 1;
            }
            if let (Some(skin), Some(binds)) = (skinned, &shared_binds) {
                commands.entity(child).insert(SkinnedMesh {
                    inverse_bindposes: binds.clone(),
                    joints: skin.joints.iter().map(|&node| nodes[node]).collect(),
                });
                let node_world = to_mat4(&ir.nodes[part.node].world);
                match self.rest_box.filter(|_| culled) {
                    Some(rest) => {
                        let fixed_box = kjk_game::fixed_bounds::skinned(rest, node_world);
                        commands.entity(child).insert((
                            fixed_box,
                            kjk_game::fixed_bounds::FixedBox(fixed_box),
                            bevy::camera::visibility::NoAutoAabb,
                        ));
                    }
                    None if culled => {
                        commands
                            .entity(child)
                            .insert(bevy::camera::visibility::DynamicSkinnedMeshBounds);
                    }
                    None => {
                        commands
                            .entity(child)
                            .insert(bevy::camera::visibility::NoFrustumCulling);
                    }
                }
            }
            // A solid surface of a door or placeable: see-through or glowing
            // ones cast no shadow.
            if self.area.shadowed && !is_room && surface.is_opaque() {
                self.solid = true;
            }
            commands.entity(parent_entity).add_child(child);
            out.push((child, spawned.0, spawned.1, skinned.is_some()));
        }
        self.tally.drawn += 1;
        out
    }

    /// The material one mesh of a blade a mod ships is drawn with
    /// (`BladeSpec::meshes`): by its texture's TXI, as KOTOR draws a hilt's
    /// mesh (its glows added), lit as `Lighting::shipped_blade` says, its
    /// flip-book cycling. `plane` says for one of the blade's own planes
    /// (`BladeSpec::planes`) whether it covers what is behind it. `None`
    /// when its texture did not load.
    fn shipped_material(
        &mut self,
        stores: &mut Stores,
        part: &asset_odyssey::model::MeshIr,
        plane: Option<bool>,
    ) -> Option<Handle<OdysseyMaterial>> {
        let (name, image) = self.textures.get_key_value(part.texture.as_deref()?)?;
        let facts = &self.irs.get(*name)?.facts;
        let image = Some(image.clone());
        let made = match plane {
            Some(covers) => blade_plane_material(image, part, (facts, covers), &self.area),
            None => shipped_odyssey_material(image, part, facts, &self.area),
        };
        let material = stores.materials.add(made);
        if let Some((frames, fps)) = self.frames.get(*name) {
            self.flipbooks
                .push((material.clone(), frames.clone(), *fps));
        }
        Some(material)
    }

    /// A saber blade (`index` in `LoadedScene::blades` and `LiveBlades`)
    /// grown from `hilt`: its glow, core and trail meshes, or the meshes of
    /// the blade its mod ships, hang under its `Blade` entity, so retiring
    /// it (`RetiredBlades`) takes them all.
    pub fn blade(
        &mut self,
        commands: &mut Commands,
        stores: &mut Stores,
        (index, spec): (usize, &kjk_game::viewer::BladeSpec),
        hilt: Entity,
    ) {
        let mut parts = Vec::new();
        let mut shipped = Vec::new();
        let facts = |name: &str| self.irs.get(name).map(|texture| &texture.facts);
        let planes = kjk_game::weapons::blade_planes(&spec.planes, facts);
        let (origin, dir) = (Vec3::from_array(spec.origin), Vec3::from_array(spec.dir));
        let reach = if spec.meshes.is_empty() {
            kjk_game::weapons::planes_reach(&planes, origin, dir)
        } else {
            spec.reach
        };
        if !spec.trail_only {
            let own = planes.iter().map(|&(plane, covers)| (plane, Some(covers)));
            for (part, plane) in spec.meshes.iter().map(|part| (part, None)).chain(own) {
                let Some(material) = self.shipped_material(stores, part, plane) else {
                    continue;
                };
                let mesh = stores.meshes.add(blade_mesh(Vec::new(), Vec::new()));
                parts.push((mesh.clone(), material));
                shipped.push(Shipped {
                    mesh,
                    positions: part
                        .positions
                        .iter()
                        .copied()
                        .map(Vec3::from_array)
                        .collect(),
                    normals: part.normals.iter().copied().map(Vec3::from_array).collect(),
                    uvs: part.uv1.clone(),
                    indices: part.indices.clone(),
                });
            }
        }
        // A colour JA has no blade of: KOTOR's own texture's colour on
        // JA's blade (`BladeSpec::own`).
        let own = spec
            .own
            .as_deref()
            .and_then(|name| kjk_game::weapons::own_colour(name, self.irs.get(name)?));
        // A blade of its own planes is as bright as those that add light, or
        // as its texture is when none does.
        let own = match planes.first().filter(|_| spec.meshes.is_empty()) {
            Some((plane, covers)) => plane.texture.as_deref().and_then(|name| {
                let texture = self.irs.get(name)?;
                if *covers {
                    Some(kjk_game::weapons::covering_colour(texture))
                } else {
                    kjk_game::weapons::own_colour(name, texture)
                }
            }),
            None => own,
        };
        // The trail keeps its texture: its colour is its vertices'.
        let material = |name: &str, recolour: bool, glow: f32| {
            let made = OdysseyMaterial::new(
                Vec4::ONE,
                self.textures.get(name).cloned(),
                None,
                None,
                Surface::AddOne,
                &Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: true,
                    room_flat: false,
                    fogged: false,
                },
                &self.area,
            )
            .glowing(glow);
            match own.filter(|_| recolour) {
                Some(colour) => made.recoloured(colour),
                None => made,
            }
        };
        let mut list = |made: OdysseyMaterial, coloured: bool| {
            QuadList::new(
                made,
                coloured,
                (
                    &mut *stores.meshes,
                    &mut *stores.buffers,
                    &mut *stores.materials,
                ),
            )
        };
        let glow = list(material(&spec.glow, true, BLADE_GLOW), false);
        let core = list(material(&spec.core, true, BLADE_CORE_GLOW), false);
        let trail_quads = list(material(&spec.trail_texture, false, 1.0), true);
        let trail_core_name = map_build::ja_files::second_stage(&spec.trail_texture);
        // Non-lightsaber melee weapons (`trail_only`) have no glowing plasma
        // core; adding the un-faded white second stage turns vibroswords into
        // blinding white lightsaber blades mid-swing.
        let trail_core = (!spec.trail_only && self.textures.contains_key(trail_core_name.as_str()))
            .then(|| list(material(&trail_core_name, false, 1.0), true));
        let mut glow_parts = Vec::new();
        let mut trail_parts = Vec::new();
        for (mesh, material) in parts {
            glow_parts.push((mesh, material));
        }
        // A blade whose textures are missing keeps JA's sprites, as a tube
        // would draw a hard white cylinder without them.
        let capsule_textures = match (
            self.textures.get(spec.glow.as_str()),
            self.textures.get(spec.core.as_str()),
        ) {
            (Some(glow), Some(core))
                if !spec.trail_only && shipped.is_empty() && crate::saber_capsule::enabled() =>
            {
                Some((glow.clone(), core.clone()))
            }
            _ => None,
        };
        let capsule = capsule_textures.map(|(glow, core)| {
            use crate::saber_capsule::Part;
            (
                stores.looks.mesh(stores.meshes),
                Part::ALL.map(|part| {
                    let material =
                        stores
                            .looks
                            .material(stores.capsules, (&glow, &core), own, part);
                    (part, material)
                }),
            )
        });
        if !spec.trail_only && shipped.is_empty() && capsule.is_none() {
            glow_parts.push(glow.drawn());
            glow_parts.push(core.drawn());
        }
        if !spec.trail.is_empty() || spec.live {
            trail_parts.push(trail_quads.drawn());
            if let Some(core) = &trail_core {
                trail_parts.push(core.drawn());
            }
        }
        let mut glow_entities = Vec::with_capacity(glow_parts.len());
        let mut trail_entities = Vec::with_capacity(trail_parts.len());
        let mut capsule_parts = Vec::new();
        let parent = commands
            .spawn((SceneEntity, Transform::IDENTITY, Visibility::default()))
            .with_children(|blade| {
                for (mesh, material) in glow_parts {
                    let id = blade
                        .spawn((
                            Mesh3d(mesh),
                            MeshMaterial3d(material),
                            Transform::IDENTITY,
                            Visibility::Hidden,
                            bevy::camera::primitives::Aabb::default(),
                            bevy::camera::visibility::NoAutoAabb,
                            kjk_game::passes::DynamicLegacyBounds::Empty,
                        ))
                        .id();
                    glow_entities.push(id);
                }
                if let Some((mesh, parts)) = capsule {
                    for (part, material) in parts {
                        let entity = blade
                            .spawn((
                                Mesh3d(mesh.clone()),
                                MeshMaterial3d(material.clone()),
                                crate::saber_capsule::guard_tag(spec.guard),
                                Transform::IDENTITY,
                                Visibility::Hidden,
                                UNIT_BOX,
                                bevy::camera::visibility::NoAutoAabb,
                                kjk_game::passes::DynamicLegacyBounds::Empty,
                            ))
                            .id();
                        capsule_parts.push(CapsulePart {
                            part,
                            entity,
                            material,
                        });
                    }
                }
                for (mesh, material) in trail_parts {
                    let id = blade
                        .spawn((
                            Mesh3d(mesh),
                            MeshMaterial3d(material),
                            Transform::IDENTITY,
                            Visibility::Hidden,
                            bevy::camera::primitives::Aabb::default(),
                            bevy::camera::visibility::NoAutoAabb,
                            kjk_game::passes::DynamicLegacyBounds::Empty,
                        ))
                        .id();
                    trail_entities.push(id);
                }
            })
            .id();
        self.join_cell(commands, parent);
        commands.entity(parent).insert(Blade {
            spec: index,
            live: spec.live.then(Live::default),
            trail_only: spec.trail_only,
            hilt,
            origin,
            dir,
            length: spec.length,
            radius: spec.radius,
            glow,
            core,
            extend: spec
                .extend
                .iter()
                .map(|&(t, l)| (t, [l, 0.0, 0.0]))
                .collect(),
            period: spec.period,
            trail: spec.trail.clone(),
            trail_quads,
            trail_core,
            trail_color: {
                let raw = own.unwrap_or(spec.trail_color);
                if spec.trail_only {
                    raw.map(|c| c * 0.45)
                } else {
                    raw
                }
            },
            shown: spec.shown.clone(),
            glow_empty: true,
            trail_empty: true,
            glow_entities,
            trail_entities,
            shipped,
            reach,
            capsule: capsule_parts,
        });
    }
}

fn retire_blades(
    mut retired: ResMut<RetiredBlades>,
    blades: Query<(Entity, &Blade), Without<DormantCell>>,
    mut lives: ResMut<LiveBlades>,
    mut commands: Commands,
) {
    if retired.0.is_empty() {
        return;
    }
    for (entity, blade) in &blades {
        if retired.0.contains(&blade.spec) {
            commands.entity(entity).despawn();
            if let Some(live) = lives.0.get_mut(blade.spec) {
                *live = LiveBlade::default();
            }
        }
    }
    retired.0.clear();
}

/// A mesh of the scene whose vertices carry the bake's light of a
/// placeable (`placeable_light::BakedPlaceable`), in their colours.
#[derive(Clone, Debug)]
pub struct VertexLitMesh {
    pub mesh: AssetId<Mesh>,
    /// The placeable's model, by its number in the scene.
    pub model: usize,
    /// Each lit part of the model in the mesh.
    pub parts: Vec<LitRange>,
}

/// A part of a model whose vertices carry light from the bake, in a mesh
/// (`VertexLitMesh`).
#[derive(Clone, Debug)]
pub struct LitRange {
    /// Its index among the model's meshes.
    pub part: usize,
    /// Its first vertex in the mesh.
    pub first: usize,
    /// The part's vertex of each vertex of the mesh from `first`, for a
    /// piece of a see-through mesh. `None` when they are the part's
    /// vertices in their order.
    pub corners: Option<Vec<u32>>,
    /// Whether it is a room's light per corner (`room_flat_light`), and not
    /// a placeable's light (`placeable_light`).
    pub room: bool,
}

/// What a room's light per corner is made from (`room_flat_light::light`),
/// besides the lightmaps: the meshes the room is drawn with.
#[derive(Clone)]
pub struct RoomCorners {
    pub draw: Vec<asset_odyssey::model::MeshIr>,
}

/// The meshes of the scene that carry light from the bake in their
/// vertices, so a new bake of the same scene can be put in their place
/// without spawning the scene again (`bake_swap`).
#[derive(Resource, Clone, Default)]
pub struct BakedLightMeshes {
    pub meshes: Vec<VertexLitMesh>,
    /// The rooms whose meshes carry a light per corner, which the spawner
    /// reads from the baked lightmaps (`room_flat_light`), by the room's
    /// model's number in the scene.
    pub rooms: BTreeMap<usize, RoomCorners>,
    /// The rooms' meshes that keep their own look and take no light per
    /// corner under any bake (`room_flat_light::takes_light`), by the room's
    /// model's number and the mesh's.
    pub refused: std::collections::BTreeSet<(usize, usize)>,
}

/// Present when the meshes that carry the bake's light of a placeable keep
/// their data in main memory, so a new bake can be put in their vertices'
/// colours (`bake_swap`). kjk Studio asks for it. The game does not, and
/// those meshes keep their data on the graphics card only.
#[derive(Resource, Default)]
pub struct KeepBakeLitMeshes;

/// The handles of the textures that the spawner loaded for each newly spawned
/// [`RenderCell`], by name, from `SceneSpawn` until `WarmupStart`. Keyed per
/// cell so simultaneous dual-cell spawns never overwrite each other.
#[derive(Resource, Default)]
pub struct SceneTextures(pub BTreeMap<RenderCell, BTreeMap<String, Handle<Image>>>);

impl SceneTextures {
    pub fn for_cell(&self, cell: RenderCell) -> Option<&BTreeMap<String, Handle<Image>>> {
        self.0.get(&cell)
    }
}

/// Lets go of transient `SceneTextures` handles for the active primary cell
/// once `SceneSpawn`..`WarmupStart` consumers (`scene_fx`) have read them, and
/// prunes CPU pixel buffers ONLY for `CellRenderState::Active` cells (`H4`) —
/// keeping `ResidentHidden` cells' `SceneTextures` and pixels intact until they
/// are promoted and laid out, and bypassing `ActiveScenes` change detection
/// (`L1`). The handles of an active cell's laid-out effects stay, because
/// `scene_fx` makes the effects again when the player comes back to the cell.
pub(crate) fn forget_scene_textures(
    mut textures: ResMut<SceneTextures>,
    scenes: Option<ResMut<ActiveScenes>>,
    animated: Option<Res<AnimatedMaterials>>,
    keep_pixels: Option<Res<kjk_game::scene::KeepSceneTexturePixels>>,
) {
    let Some(mut scenes) = scenes else {
        textures.0.clear();
        return;
    };
    // Retain `SceneTextures` entries for `ResidentHidden` / `PendingSpawn` cells
    // so `scene_fx::spawn_laid_out` finds them upon later promotion (`H4`).
    textures.0.retain(|&cell, handles| {
        let Some(entry) = scenes.entry(cell) else {
            return false;
        };
        if entry.state == CellRenderState::Active {
            handles.retain(|name, _| entry.scene.effects.blends.contains_key(name));
        }
        !handles.is_empty()
    });
    if keep_pixels.is_some() {
        return;
    }
    let any_to_prune = scenes
        .iter()
        .any(|(_, entry)| !entry.pixels_pruned && entry.state == CellRenderState::Active);
    if !any_to_prune {
        return;
    }
    let scenes = scenes.bypass_change_detection();
    for (&cell, entry) in scenes.iter_mut() {
        if entry.pixels_pruned || entry.state != CellRenderState::Active {
            continue;
        }
        let Some(loaded) = entry.scene_mut() else {
            continue;
        };
        // The memory of the pixels is freed on another thread, because that
        // takes too long for the frame that shows the cell.
        let stored = std::mem::take(&mut loaded.stored_lightmaps);
        let mut keep_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(grass) = &loaded.grass {
            keep_keys.insert(grass.texture.clone());
            for patch in &grass.patches {
                if let Some(lm) = &patch.lightmap {
                    keep_keys.insert(lm.clone());
                }
            }
        }
        if let Some(animated) = animated.as_deref() {
            for mode_entry in &animated.mode_swapped {
                if mode_entry.cell == cell
                    && let Some((name, _)) = &mode_entry.rescaled_diffuse
                {
                    keep_keys.insert(name.clone());
                }
            }
        }
        // B3/M9: Retain particle emitter textures needed by `own_fx::bind` (which
        // runs after `WarmupStart` and again on runtime `made` spawns).
        for own in &loaded.own_fx {
            for name in kjk_game::model_fx::texture_names((&own.fx, &own.chunks)) {
                keep_keys.insert(name.clone());
            }
        }
        let pixels: Vec<_> = (loaded.textures.iter_mut())
            .filter(|(name, _)| !keep_keys.contains(name.as_str()))
            .map(|(_, tex)| kjk_game::viewer::take_texture_pixels(tex))
            .collect();
        kjk_game::stream_loader::drop_off_thread((stored, pixels));
        entry.pixels_pruned = true;
    }
}

/// Initializes the Milestone 2/3 streaming resources on `app` (shared by
/// `ScenePlugin` and M2/M3 probes).
pub(crate) fn init_streaming_resources(app: &mut App) {
    app.init_resource::<kjk_game::vram_pool::AssetTexturePool>()
        .init_resource::<kjk_game::vram_pool::CellVramLedger>()
        .init_resource::<kjk_game::vram_pool::PrimaryStreamSlot>()
        .init_resource::<kjk_game::vram_pool::StreamSlotAllocator>()
        .init_resource::<kjk_game::hardware_budget::GpuStreamingClass>()
        .init_resource::<crate::cell_streamer::CellUploadQueue>()
        .init_resource::<crate::cell_streamer::CellTeardownQueue>()
        .init_resource::<kjk_game::scene::ActiveScenes>()
        .init_resource::<kjk_game::scene::PrimarySceneRev>()
        .init_resource::<kjk_game::scene::DeferredPrimaryRev>()
        .init_resource::<kjk_game::scene::RenderOrigin>()
        .init_resource::<kjk_game::scene::ActiveFrameResolver>()
        .init_resource::<kjk_game::scene::TeardownPolicy>();
}

/// Bundled streaming resources for [`spawn_cells`] (keeping system param count
/// well under Bevy's tuple limit).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct StreamingSpawnState<'w> {
    pool: Option<ResMut<'w, kjk_game::vram_pool::AssetTexturePool>>,
    ledger: Option<ResMut<'w, kjk_game::vram_pool::CellVramLedger>>,
    upload_queue: Option<ResMut<'w, crate::cell_streamer::CellUploadQueue>>,
    keep_pixels: Option<Res<'w, kjk_game::scene::KeepSceneTexturePixels>>,
    render_origin: Option<Res<'w, RenderOrigin>>,
    frames: Option<Res<'w, kjk_game::scene::ActiveFrameResolver>>,
}

/// Phase 1 of multi-cell mounting (`B4`): spawns ECS geometry, GPU images,
/// materials, meshes, and per-cell [`CellAreaData`] for every `PendingSpawn`
/// entry in [`ActiveScenes`] WITHOUT writing any area-wide global resource.
///
/// Mounting Cell B hidden (`ResidentHidden` + `DormantCell`) leaves 100% of
/// Cell A's globals (`Culling`, `RoomQueries`, `PrimaryStreamSlot`,
/// `PrimaryRaySlot`, `light_mode`, `GRID`, `FittedVolumeLights`, `LiveBlades`,
/// `SceneLights`, `RoomSurfaces`, `WarmupModule`, `WATER_SDF`, `ClearColor`,
/// `AreaFogColor`, `AREA_FAR`) untouched!
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_cells(
    mut commands: Commands,
    mut scenes: ResMut<ActiveScenes>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut assets: ModelAssets,
    (mut scene_textures, mut light_meshes, keep_lit): (
        ResMut<SceneTextures>,
        ResMut<BakedLightMeshes>,
        Option<Res<KeepBakeLitMeshes>>,
    ),
    mut animated: Option<ResMut<AnimatedMaterials>>,
    mut streaming: StreamingSpawnState,
    mut jobs: Option<ResMut<SpawnJobs>>,
) {
    let pending: Vec<(RenderCell, bool)> = scenes
        .iter()
        .filter_map(|(&cell, entry)| match entry.state {
            CellRenderState::PendingSpawn { hidden } => Some((cell, hidden)),
            _ => None,
        })
        .collect();
    if pending.is_empty() {
        return;
    }

    // A hidden neighbour is not begun while video memory is short, so that its
    // textures do not take the room that freeing just made. The one that mounted
    // it tries again later.
    let short = kjk_game::video_memory::pressure() != kjk_game::video_memory::Pressure::Normal;
    let origin = streaming
        .render_origin
        .as_deref()
        .copied()
        .unwrap_or(RenderOrigin::default());
    let default_frames = kjk_game::scene::ActiveFrameResolver::default();
    let bypass_pool = streaming.keep_pixels.is_some();
    let enhanced = lighting.is_some_and(|l| l.enhanced());

    for (cell, hidden) in pending {
        let slot = cell.slot();
        // Another thread makes the entities of a hidden cell, and they come
        // into the world in parts over many frames (`parted_spawn`).
        let mut jobs = jobs.as_deref_mut().filter(|_| !bypass_pool);
        let placed = jobs.as_deref_mut().and_then(|jobs| jobs.take_placed(cell));
        let mut in_parts = jobs.filter(|jobs| hidden && jobs.takes(cell));
        if hidden && placed.is_none() {
            let waits = in_parts.as_deref().is_some_and(SpawnJobs::is_busy);
            let is_begun = in_parts.as_deref().is_some_and(|jobs| jobs.works_on(cell));
            if short && !is_begun {
                scenes.turn_away(cell, 0);
            }
            if short || waits {
                continue;
            }
        }
        let Some(entry) = scenes.entry(cell) else {
            continue;
        };
        let loaded = &entry.scene;
        let root_xform = cell_root_xform(
            entry.frame,
            entry.origin_mm,
            &origin,
            streaming.frames.as_deref().unwrap_or(&default_frames),
        )
        .unwrap_or(CellRootXform::IDENTITY)
        .to_transform();
        let mut built = if let Some((built, images)) = placed {
            if let Some(pool) = streaming.pool.as_deref_mut() {
                pool.take_aside(images);
            }
            // The origin can have moved since the other thread began.
            commands.entity(built.root).insert(root_xform);
            built
        } else {
            if let Some(ledger) = streaming.ledger.as_deref_mut() {
                ledger.touch_slot(slot, !hidden);
            }
            // Adopt any early-uploaded texture handles from `CellUploadQueue`
            // (explicitly one active speculative staging queue at a time per `M4`).
            let adopted = match (
                streaming.upload_queue.as_deref_mut(),
                streaming.ledger.as_deref_mut(),
            ) {
                (Some(queue), Some(ledger)) if bypass_pool => {
                    queue.cancel_active(ledger);
                    None
                }
                (Some(queue), Some(ledger)) => {
                    queue.adopt_for_scene(&loaded.textures, &loaded.images, ledger)
                }
                _ => None,
            };
            let site = CellSite {
                cell,
                hidden,
                root_xform,
                enhanced,
                bypass_pool,
                keep_lit: keep_lit.is_some(),
            };
            let pool = streaming.pool.as_deref_mut();
            if let Some(jobs) = &mut in_parts {
                jobs.begin(loaded, site, (&mut assets, pool), adopted);
                continue;
            }
            let (images, stores) = assets.split();
            let mut out = Out::World(&mut commands, stores);
            let built = build_cell(loaded, site, (&mut *images, pool), &mut out);
            for image in &built.taken {
                kjk_game::video_memory::note_pending_image(images, image.id);
            }
            built
        };

        let area_data = &mut built.area_data;
        area_data.static_handles = (built.taken.iter())
            .filter_map(|image| Some((image.key.clone()?, image.id, image.bytes)))
            .collect();
        if let Some(ledger) = streaming.ledger.as_deref_mut() {
            for image in &built.taken {
                ledger.record_slot_texture(slot, image.id, image.bytes);
            }
            ledger.set_slot_area_map_bytes(slot, area_data.area_maps_bytes);
            if built.mesh_bytes > 0 {
                ledger.add_slot_mesh_bytes_advisory(slot, built.mesh_bytes);
            }
        }
        scene_textures.0.insert(cell, area_data.textures.clone());
        // The bake swap (`bake_swap`) works on the shown cell's meshes.
        if !hidden {
            *light_meshes = built.light_meshes;
        }
        if let Some(animated) = animated.as_deref_mut() {
            animated.adopt_for_cell(cell, built.moving);
        } else {
            let mut next_animated = AnimatedMaterials::default();
            next_animated.adopt_for_cell(cell, built.moving);
            commands.insert_resource(next_animated);
        }
        if !hidden {
            kjk_game::launch_times::record(
                "scene spawn (images, meshes, materials)",
                built.total_ms,
            );
            kjk_game::launch_times::mark("scene spawned");
        }

        if let Some(entry) = scenes.entry_mut(cell) {
            entry.root = Some(built.root);
            entry.area_data = Some(built.area_data);
            entry.state = if hidden {
                CellRenderState::ResidentHidden
            } else {
                CellRenderState::Active
            };
        }
    }
}

/// How a cell is spawned (`build_cell`).
#[derive(Clone, Copy)]
pub(crate) struct CellSite {
    pub cell: RenderCell,
    pub hidden: bool,
    pub root_xform: Transform,
    /// Under Enhanced lighting.
    pub enhanced: bool,
    pub bypass_pool: bool,
    /// See `KeepBakeLitMeshes`.
    pub keep_lit: bool,
}

/// An image that a spawned cell uses.
pub(crate) struct TakenImage {
    id: AssetId<Image>,
    bytes: usize,
    /// Its key in the texture pool, if the pool may keep it.
    key: Option<kjk_game::vram_pool::TexturePoolKey>,
}

/// Where `build_cell` puts the entities and the assets of a cell.
pub(crate) enum Out<'a, 'w, 's> {
    /// Into the world, in this frame.
    World(&'a mut Commands<'w, 's>, Stores<'a>),
    /// On a list, for the frames that follow (`parted_spawn`).
    Parts(&'a mut crate::parted_spawn::PartList),
}

impl Out<'_, '_, '_> {
    /// Makes one part of the cell. Its entities and its assets come into the
    /// world in the same frame.
    fn part<T>(&mut self, work: impl FnOnce(&mut Commands, &mut Stores) -> T) -> T {
        match self {
            Out::World(commands, stores) => work(commands, stores),
            Out::Parts(list) => list.part(work),
        }
    }
}

/// What `build_cell` found out about a cell, for `spawn_cells`.
pub(crate) struct BuiltCell {
    pub root: Entity,
    area_data: CellAreaData,
    light_meshes: BakedLightMeshes,
    moving: Moving,
    mesh_bytes: usize,
    taken: Vec<TakenImage>,
    total_ms: f64,
}

impl BuiltCell {
    /// Adds how a cell was put into the world in parts to its facts.
    pub fn note_parts(&mut self, parts: serde_json::Value) {
        if let Some(facts) = &mut self.area_data.spawn_timing_facts {
            facts["parted"] = parts;
        }
    }
}

/// Makes the images, materials, meshes and entities of the cell with the scene
/// `loaded`. It changes nothing that belongs to the whole area, and it runs on
/// any thread.
pub(crate) fn build_cell(
    loaded: &LoadedScene,
    site: CellSite,
    (images, pool): (
        &mut dyn Shelf<Image>,
        Option<&mut kjk_game::vram_pool::AssetTexturePool>,
    ),
    out: &mut Out,
) -> BuiltCell {
    let started = std::time::Instant::now();
    let (cell, hidden) = (site.cell, site.hidden);
    let slot = cell.slot();
    let culling = Culling::of_scene(loaded);
    *loaded
        .images
        .look
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = loaded.look.clone();
    *loaded
        .images
        .area_data
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(loaded.area_data.clone());
    let t_images = std::time::Instant::now();
    let (mut spawner, taken) = Spawner::sharing_pooled(
        &loaded.textures,
        loaded.area_light(),
        images,
        &loaded.images,
        pool,
        site.bypass_pool,
    );
    let images_ms = t_images.elapsed().as_secs_f64() * 1000.0;
    let t_area_maps = std::time::Instant::now();
    let mut area_map_bytes = 0usize;
    if !loaded.name.is_empty() {
        spawner.maps = kjk_game::material_maps::AreaMaps::of_area(
            loaded.look.as_deref().map(|look| &look.table),
            &loaded.models,
            &loaded.textures,
            |aux| {
                let img = material_image(aux);
                area_map_bytes =
                    area_map_bytes.saturating_add(kjk_game::vram_pool::image_vram_bytes(&img));
                images.add(img)
            },
        );
        *loaded
            .images
            .maps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = spawner.maps.share();
    }
    let area_maps_ms = t_area_maps.elapsed().as_secs_f64() * 1000.0;

    let t_models_start = std::time::Instant::now();
    spawner.in_scene_textures = true;
    spawner.keep_lit = site.keep_lit;
    spawner.default_envmap = loaded.default_envmap.as_deref();
    spawner.prepare_enhanced(site.enhanced, images);
    spawner.stored = &loaded.stored_lightmaps;
    spawner.unlit_lightmaps = &loaded.unlit_lightmaps;
    spawner.unlit_room_meshes = &loaded.unlit_room_meshes;
    spawner.render_cell = cell;
    spawner.dormant = hidden;
    spawner.ray_slot = Some(slot);

    // Lights stored in unshifted module-local Bevy space (`H2`) so hidden
    // cells never go stale across `RenderOrigin` rebases; `activate_area`
    // applies `cell_root_xform(entry.frame, entry.origin_mm, ...)` exactly once.
    let mut lights = Vec::new();
    let mut light_rooms = Vec::new();
    let mut flagged = 0usize;
    let mut surfaces = vec![Vec::new(); loaded.rooms.len()];
    let mut dynamic_types: BTreeMap<String, usize> = BTreeMap::new();
    for (index, placed) in loaded.models.iter().enumerate() {
        let frame = placement(placed);
        let room = loaded
            .rooms
            .iter()
            .position(|room| room.model == Some(index));
        if let Some(room) = room
            && loaded.lit
            && (!loaded.rooms[room].floor.is_empty() || loaded.rooms[room].floor_error.is_some())
        {
            surfaces[room] = kjk_game::shadows::surfaces(placed, game_to_bevy(), frame);
        }
        let carried_body = (loaded.own_fx.iter())
            .any(|own| own.model == index && matches!(own.plays, kjk_game::viewer::Plays::Body));
        for light in placed.ir.lights.iter().filter(|light| {
            if carried_body {
                return false;
            }
            let node = placed.ir.nodes[light.node].name.to_ascii_lowercase();
            !(loaded.own_fx.iter())
                .any(|own| own.model == index && own.fx.animates_light(&node, light))
        }) {
            let local = to_mat4(&placed.ir.nodes[light.node].world).transform_point3(Vec3::ZERO);
            let position = game_to_bevy() * frame.transform_point3(local);
            let key = format!(
                "type {}{}",
                light.dynamic_type,
                if light.ambient_only {
                    " ambient-only"
                } else {
                    ""
                }
            );
            *dynamic_types.entry(key).or_insert(0) += 1;
            let gpu = GpuLight {
                position_radius: position.extend(light.radius),
                color_multiplier: Vec3::from_array(light.color).extend(light.multiplier),
                kind: UVec4::new(u32::from(light.ambient_only), light.dynamic_type, 0, 0),
                ..Default::default()
            };
            flagged += usize::from(light.shadow && !light.ambient_only);
            lights.push(gpu);
            light_rooms.push(room);
        }
    }
    if let Some(sun) = &loaded.sun {
        let gpu = GpuLight {
            position_radius: (game_to_bevy() * Vec3::from_array(sun.at)).extend(sun.radius),
            color_multiplier: Vec3::from_array(sun.colour).extend(sun.multiplier),
            kind: UVec4::new(0, 2, 0, 0),
            ..Default::default()
        };
        match (lights.iter()).position(|light: &GpuLight| {
            light.position_radius.w >= kjk_game::shadows::SUN_RADIUS && light.kind.x == 0
        }) {
            Some(at) => lights[at] = gpu,
            None => {
                lights.push(gpu);
                light_rooms.push(None);
            }
        }
    }
    if loaded.lit
        && let Ok(path) = std::env::var("KJK_FOUND_LIGHTS")
    {
        match std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                serde_json::from_str::<Vec<serde_json::Value>>(&text).map_err(|e| e.to_string())
            }) {
            Ok(found) => {
                let three = |value: &serde_json::Value| -> Option<Vec3> {
                    let v = value.as_array()?;
                    Some(Vec3::new(
                        v.first()?.as_f64()? as f32,
                        v.get(1)?.as_f64()? as f32,
                        v.get(2)?.as_f64()? as f32,
                    ))
                };
                for light in &found {
                    let (Some(at), Some(colour), Some(radius)) = (
                        three(&light["at"]),
                        three(&light["colour"]),
                        light["radius"].as_f64(),
                    ) else {
                        continue;
                    };
                    let rooms = light["rooms"].as_bool().unwrap_or(false);
                    let way = three(&light["way"])
                        .map(|way| (game_to_bevy() * way).normalize_or_zero())
                        .unwrap_or(Vec3::ZERO);
                    let half = light["half"].as_f64().unwrap_or(0.0) as f32;
                    let aim = three(&light["aim"])
                        .map(|aim| (game_to_bevy() * aim).normalize_or_zero())
                        .unwrap_or(Vec3::ZERO);
                    let cone = light["cone"].as_f64().unwrap_or(0.0) as f32;
                    lights.push(GpuLight {
                        position_radius: (game_to_bevy() * at).extend(radius as f32),
                        color_multiplier: colour.extend(1.0),
                        kind: UVec4::new(
                            0,
                            if rooms {
                                kjk_game::lights::LIGHT_DYNAMIC_ALL
                            } else {
                                2
                            },
                            if rooms {
                                kjk_game::lights::LIGHT_COMBAT
                            } else {
                                0
                            },
                            0,
                        ),
                        way: way.extend(half),
                        aim: aim.extend(cone),
                        ..Default::default()
                    });
                    light_rooms.push(None);
                }
                info!("KJK_FOUND_LIGHTS: {} lights from {path}", lights.len());
            }
            Err(error) => warn!("KJK_FOUND_LIGHTS: {path}: {error}"),
        }
    }

    let root_vis = if hidden {
        Visibility::Hidden
    } else {
        Visibility::default()
    };
    let root = out.part(|commands, _| {
        let mut root = commands.spawn((
            site.root_xform,
            root_vis,
            SceneEntity,
            CellSceneRoot(cell),
            CellMember(cell),
        ));
        if hidden {
            root.insert(DormantCell);
        }
        root.id()
    });

    let mut node_entities: Vec<Vec<Entity>> = Vec::with_capacity(loaded.models.len());
    let mut model_roots: Vec<Entity> = Vec::with_capacity(loaded.models.len());
    let doors: BTreeSet<usize> = loaded.doors.iter().map(|door| door.model).collect();
    let placeables: BTreeSet<usize> = (loaded.instance_models.values())
        .copied()
        .filter(|model| !doors.contains(model))
        .collect();
    let referenced_models: BTreeSet<usize> = loaded
        .own_fx
        .iter()
        .map(|fx| fx.model)
        .chain(loaded.models.iter().filter_map(|p| p.hook.map(|(m, _)| m)))
        .collect();
    spawner.stunt_nodes = (loaded.cutscene_models.values())
        .flat_map(|model| model.animations.iter())
        .flat_map(clip_node_names)
        .collect();
    let mut boxes = kjk_game::shadows::BoxTally::default();
    for (index, placed) in loaded.models.iter().enumerate() {
        let room = loaded
            .rooms
            .iter()
            .position(|room| room.model == Some(index));
        let is_room = !loaded.lit || room.is_some();
        spawner.room = room;
        spawner.walled = room.is_some_and(|room| {
            !loaded.rooms[room].floor.is_empty() || loaded.rooms[room].floor_error.is_some()
        });
        spawner.solid = false;
        spawner.bakes = !is_room && !placeables.contains(&index) && !doors.contains(&index);
        spawner.merge_prop = !is_room
            && placeables.contains(&index)
            && !doors.contains(&index)
            && !loaded.stunt_placeables.contains(&index);
        spawner.room_referenced = referenced_models.contains(&index);
        spawner.vertex_light = loaded.probes.placeables.get(&index).cloned();
        spawner.light_model = index;
        let (model_root, nodes) = out.part(|commands, stores| {
            let (model_root, nodes) = spawner.placed(
                commands,
                stores,
                (placed, index, is_room),
                (root, &node_entities, 0),
            );
            let mut model = commands.entity(model_root);
            if spawner.solid
                && placeables.contains(&index)
                && let Some((shadow, boxed)) = boxes.tiled(&local_triangles(&placed.ir))
            {
                model.insert(shadow);
                if !boxed {
                    model.insert(kjk_game::shadows::TileOnly);
                }
            }
            if doors.contains(&index) {
                model.insert((
                    crate::ray_structures::DoorModel,
                    crate::ray_structures::RaySlot(slot),
                ));
            } else if spawner.solid && placeables.contains(&index) {
                model.insert(crate::ray_structures::RaySlot(slot));
            }
            if let Some(room) = room {
                model.insert(RoomOf(room));
            }
            (model_root, nodes)
        });
        model_roots.push(model_root);
        node_entities.push(nodes);
    }
    spawner.room = None;
    spawner.walled = false;
    spawner.merge_prop = false;
    spawner.room_referenced = false;
    spawner.vertex_light = None;
    spawner.keep_part = false;
    spawner.lit_part = None;

    out.part(|commands, stores| {
        for (index, spec) in loaded.blades.iter().enumerate() {
            if let Some(&hilt) = model_roots.get(spec.model) {
                spawner.blade(commands, stores, (index, spec), hilt);
            }
        }
        for shown in &loaded.shown {
            if let Some(&entity) = model_roots.get(shown.model) {
                commands.entity(entity).insert(ShownDuring {
                    ranges: shown.ranges.clone(),
                    period: shown.period,
                });
                if !shown.path.is_empty() {
                    let keys = shown
                        .path
                        .iter()
                        .map(|(t, m)| {
                            let (_, rotation, translation) =
                                to_mat4(m).to_scale_rotation_translation();
                            (*t, translation, rotation)
                        })
                        .collect();
                    commands.entity(entity).insert(FollowPath {
                        keys,
                        period: shown.period,
                    });
                }
            }
        }
    });

    let tally = &spawner.tally;
    let refused: Vec<String> = loaded
        .models
        .iter()
        .flat_map(|placed| {
            placed
                .ir
                .refusals
                .iter()
                .map(move |(node, why)| format!("{}/{node}: {why:?}", placed.ir.name))
        })
        .collect();
    let untextured: Vec<String> = loaded
        .models
        .iter()
        .flat_map(|placed| {
            placed
                .ir
                .meshes
                .iter()
                .filter(|mesh| mesh.texture.is_none())
                .map(move |mesh| {
                    let node = &placed.ir.nodes[mesh.node].name;
                    format!("{}/{node} (lightmap {:?})", placed.ir.name, mesh.lightmap)
                })
        })
        .collect();
    let floor_mismatches: Vec<String> = loaded
        .rooms
        .iter()
        .enumerate()
        .filter_map(|(index, room)| {
            let [a, b, c] = room.floor.first()?;
            let (x, y) = ((a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0);
            let found = room_at(&loaded.rooms, x, y);
            (found != Some(index)).then(|| {
                let found = found.map(|found| loaded.rooms[found].name.as_str());
                format!("{} -> {found:?}", room.name)
            })
        })
        .collect();
    let seen_only: Vec<&str> = loaded
        .rooms
        .iter()
        .filter(|room| room.floor.is_empty() && room.floor_error.is_none())
        .map(|room| room.name.as_str())
        .collect();
    let unread_floors: Vec<&str> = loaded
        .rooms
        .iter()
        .filter_map(|room| room.floor_error.as_deref())
        .collect();
    let scene_facts = serde_json::json!({
        "name": loaded.name,
        "models": loaded.models.len(),
        "instances": loaded.instances,
        "creatures": loaded.creatures,
        "creature_refusals": loaded.creature_refusals,
        "meshes": tally.drawn,
        "lightmapped": tally.lightmapped,
        "surfaces": tally.surfaces,
        "hidden_no_texture_loaded": tally.hidden,
        "skinned_meshes": tally.skinned_meshes,
        "dangly_meshes": tally.dangly,
        "vertex_lit_meshes": tally.vertex_lit,
        "see_through_split": { "meshes": tally.split[0], "pieces": tally.split[1] },
        "batching": {
            "room_parts_merged": tally.room_parts_merged,
            "room_merged_draws": tally.room_merged_draws,
            "prop_parts_merged": tally.prop_parts_merged,
            "prop_merged_draws": tally.prop_merged_draws,
            "mesh_cache_hits": tally.mesh_cache_hits,
            "room_nodes_pruned": tally.room_nodes_pruned,
        },
        "animated": tally.animated,
        "missing_clips": loaded.missing_clips,
        "creature_notes": loaded.creature_notes,
        "weapons": loaded.weapons,
        "skin_vertices_weight_below_half": tally.unweighted_skins,
        "lights": lights.len(),
        "shadow_boxes": boxes.facts(),
        "shadow_flagged": flagged,
        "light_types": dynamic_types,
        "ambient": loaded.ambient,
        "envmaps": tally.envmaps,
        "additive_without_hint": tally.additive_without_hint,
        "odd_blending": loaded
            .textures
            .iter()
            .filter_map(|(name, texture)| {
                texture.facts.odd_blending.as_ref().map(|value| format!("{name}: {value}"))
            })
            .collect::<Vec<_>>(),
        "materials": spawner.materials_made(),
        "refused": refused,
        "untextured": untextured,
        "entry": loaded.entry,
        "floor_mismatches": floor_mismatches,
        "seen_only_rooms": seen_only,
        "unread_floors": unread_floors,
        "fog": loaded.fog.map(|fog| serde_json::json!({
            "color": fog.color, "near": fog.near, "far": fog.far,
        })),
        "vis": loaded.rooms.iter().map(|room| (room.name.as_str(), &room.visible)).collect::<BTreeMap<_, _>>(),
        "textures": loaded.textures.len(),
        "missing_textures": loaded.missing,
        "missing_texture_stand_ins": loaded
            .missing
            .iter()
            .map(|name| (name.as_str(), kjk_game::viewer::stand_in(loaded, name)))
            .collect::<BTreeMap<_, _>>(),
        "missing_models": loaded.missing_models,
    });
    let tally_drawn = tally.drawn;
    let uv_scrolling_count = spawner.scrolling.len();
    let flipbooks_count = spawner.flipbooks.len();
    let cutout_mips_facts = serde_json::json!({
        "textures": spawner.cutouts.used.len(),
        "bytes": spawner.cutouts.bytes,
    });

    let tex_map: BTreeMap<String, Handle<Image>> = spawner
        .textures
        .iter()
        .map(|(&name, handle)| (name.to_owned(), handle.clone()))
        .collect();

    let models_ms = t_models_start.elapsed().as_secs_f64() * 1000.0;
    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    let spawn_timing_facts = serde_json::json!({
        "images_ms": images_ms,
        "area_maps_ms": area_maps_ms,
        "models_ms": models_ms,
        "total_ms": total_ms,
        "upload_fallback_count": kjk_game::scene::upload_fallback_count(),
    });

    let mut fog_color = loaded.fog.as_ref().map_or([0.0; 3], |fog| fog.color);
    if let Some(colour) =
        kjk_game::look_file::Look::area(loaded.look.as_deref()).and_then(|look| look.fog_color)
    {
        fog_color = colour;
    }
    let view_far = loaded
        .look
        .as_deref()
        .and_then(|look| look.view_far)
        .unwrap_or(PerspectiveProjection::default().far);
    let warmup_module =
        (!loaded.name.is_empty()).then(|| kjk_game::pipelines::module_of(&loaded.name));

    let area_data = CellAreaData {
        culling,
        lights,
        light_rooms,
        room_surfaces: surfaces.into(),
        static_handles: Vec::new(),
        textures: tex_map,
        area_maps_bytes: area_map_bytes,
        blades_count: loaded.blades.len(),
        warmup_module,
        fog_color,
        view_far,
        grass_spawned_enhanced: None,
        scene_fx_spawned: false,
        scene_facts: Some(scene_facts),
        spawn_timing_facts: Some(spawn_timing_facts),
        uv_scrolling_count,
        flipbooks_count,
        cutout_mips_facts: Some(cutout_mips_facts),
    };

    info!(
        "scene {} (cell {:?}, hidden={hidden}): {} models, {tally_drawn} meshes, {} textures ({} as compressed blocks), {} missing, {} refused",
        loaded.name,
        cell,
        loaded.models.len(),
        loaded.textures.len(),
        loaded
            .textures
            .values()
            .filter(|texture| texture.encoding.is_blocks())
            .count(),
        loaded.missing.len(),
        refused.len()
    );
    for why in &loaded.creature_refusals {
        warn!("scene {}: creature not drawn, refused: {why}", loaded.name);
    }
    if !loaded.missing_models.is_empty() {
        warn!(
            "scene {}: models not in the install: {}",
            loaded.name,
            loaded.missing_models.join(", ")
        );
    }

    BuiltCell {
        root,
        area_data,
        light_meshes: std::mem::take(&mut spawner.light_meshes),
        moving: spawner.take_moving(),
        mesh_bytes: spawner.mesh_bytes_added,
        taken,
        total_ms,
    }
}

/// Alias for downstream `.after(crate::spawn::spawn_scene)` orderings so they
/// run after both [`spawn_cells`] and [`activate_area`] have completed.
pub(crate) use activate_area as spawn_scene;

/// Registers the full cell-lifecycle spawn/activate/teardown chain on `app`
/// (used by headless streaming probes).
#[cfg(feature = "probes")]
pub(crate) fn add_spawn_systems(app: &mut App) {
    app.init_resource::<ActiveScenes>()
        .init_resource::<PrimarySceneRev>()
        .init_resource::<kjk_game::scene::DeferredPrimaryRev>()
        .init_resource::<kjk_game::scene::RenderOrigin>()
        .init_resource::<ActiveWaterSdfParams>()
        .init_resource::<BakedLightMeshes>()
        .add_message::<CellAdded>()
        .add_message::<CellRemoved>()
        .add_message::<PrimaryCellChanged>()
        .add_systems(
            Update,
            (
                apply_render_origin_rebase,
                mark_hidden,
                (spawn_cells, activate_area).chain().in_set(SceneSpawn),
                crate::cell_streamer::tick_cell_teardown_queue,
            )
                .chain(),
        );
}

/// Active shifted `WATER_SDF_PARAMS` mirror so `apply_render_origin_rebase`
/// can adjust `bounds.xy` and `info.x` in place without re-rasterizing the SDF.
#[derive(Resource, Default, Clone, Copy)]
pub(crate) struct ActiveWaterSdfParams(pub kjk_game::water_sdf::WaterSdfParams);

/// Bundled resources updated atomically by [`apply_render_origin_rebase`].
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct RebaseResources<'w> {
    culling: Option<ResMut<'w, Culling>>,
    room_queries: Option<ResMut<'w, kjk_game::room_queries::RoomQueries>>,
    draping: Option<ResMut<'w, kjk_game::loose_parts::Draping>>,
    sway_slots: Option<ResMut<'w, kjk_game::dangly::SwaySlots>>,
    temporal_cut: Option<ResMut<'w, kjk_game::temporal::TemporalCut>>,
    scene_lights: Option<ResMut<'w, SceneLights>>,
    area_lights: Option<ResMut<'w, kjk_game::lights::AreaLights>>,
    fitted_vol: Option<ResMut<'w, crate::volumetrics::FittedVolumeLights>>,
    fog_grid_area: Option<ResMut<'w, crate::fog_grid::FogGridArea>>,
    water_sdf: Option<ResMut<'w, ActiveWaterSdfParams>>,
    rain_params: Option<ResMut<'w, crate::rain::MapParams>>,
    rain_exposure: Option<ResMut<'w, crate::rain::RainExposure>>,
}

/// Applies a snapped [`RenderOrigin`] floating-origin rebase atomically across
/// every mounted cell root, unparented camera/atmosphere entity, cached CPU
/// coordinate (culling, occlusion queries, dangly/cloth/hair history), light
/// buffers, and world-space shader parameter uniforms (`B6`, `B7`, `H2`, `H3`, `M3`, `M7`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn apply_render_origin_rebase(
    (origin, frames): (
        Option<Res<RenderOrigin>>,
        Option<Res<kjk_game::scene::ActiveFrameResolver>>,
    ),
    scenes: Option<Res<ActiveScenes>>,
    mut cell_roots: Query<(&CellSceneRoot, &mut Transform), Without<FlyCamera>>,
    mut cameras: Query<&mut Transform, With<FlyCamera>>,
    mut steam: Query<&mut crate::atmosphere::SteamPuff>,
    mut traffic: Query<&mut crate::atmosphere::TrafficStreak>,
    mut beams: Query<&mut crate::atmosphere::LightBeam>,
    mut danglies: Query<&mut kjk_game::dangly::Dangly>,
    mut res: RebaseResources,
    mut buffers: Option<ResMut<Assets<ShaderBuffer>>>,
    mut last_state: Local<(u64, Option<sim::CellId>, [i64; 3])>,
) {
    let Some(origin) = origin else {
        return;
    };
    let current = (origin.epoch, origin.frame, origin.origin_mm);
    if current == *last_state {
        return;
    }
    let epoch_changed = origin.epoch != last_state.0;
    // On an epoch discontinuity (`RenderOrigin::reset()` or `enter_frame()`),
    // resync cached origin and recompute cell roots WITHOUT applying a stale
    // translation delta to cameras, atmosphere, or temporal caches (`H2`).
    let shift_bevy = if epoch_changed {
        Vec3::ZERO
    } else {
        origin.delta_bevy_from(last_state.2)
    };
    *last_state = current;
    let origin_bevy = origin.origin_bevy();
    let wrapped_phase = origin.wrapped_phase_bevy();

    // 1. Recompute every mounted cell root rigid transform via `cell_root_xform` (`Seam 1`).
    let default_frames = kjk_game::scene::ActiveFrameResolver::default();
    let frames_ref = frames.as_deref().unwrap_or(&default_frames);
    if let Some(scenes) = scenes.as_deref() {
        for (cell_root, mut transform) in &mut cell_roots {
            if let Some(entry) = scenes.entry(cell_root.0)
                && let Some(xf) = cell_root_xform(entry.frame, entry.origin_mm, &origin, frames_ref)
            {
                *transform = xf.to_transform();
            }
        }
    } else if shift_bevy != Vec3::ZERO {
        for (_, mut transform) in &mut cell_roots {
            transform.translation -= shift_bevy;
        }
    }

    if shift_bevy != Vec3::ZERO {
        // 2. Shift unparented scene cameras and atmosphere entities.
        for mut transform in &mut cameras {
            transform.translation -= shift_bevy;
        }
        for mut puff in &mut steam {
            puff.origin_bevy -= shift_bevy;
        }
        for mut streak in &mut traffic {
            streak.center_bevy -= shift_bevy;
        }
        for mut beam in &mut beams {
            beam.origin_bevy -= shift_bevy;
        }

        // 3. Shift cached CPU Bevy-space coordinates so cuts/jumps never false-trigger.
        if let Some(culling) = res.culling.as_deref_mut() {
            culling.shift_origin(shift_bevy);
        }
        if let Some(queries) = res.room_queries.as_deref_mut() {
            queries.shift_origin(shift_bevy);
        }
        for mut dangly in &mut danglies {
            dangly.shift_origin(shift_bevy);
        }
        if let Some(draping) = res.draping.as_deref_mut() {
            draping.shift_origin(shift_bevy);
        }
        if let Some(slots) = res.sway_slots.as_deref_mut() {
            slots.shift_world_runs(shift_bevy);
        }

        // 4. Shift world-space lights & fog-grid cones.
        if let Some(lights) = res.scene_lights.as_deref_mut() {
            for light in &mut lights.all {
                light.position_radius.x -= shift_bevy.x;
                light.position_radius.y -= shift_bevy.y;
                light.position_radius.z -= shift_bevy.z;
            }
            lights.active = None;
        }
        if let Some(fitted) = res.fitted_vol.as_deref_mut() {
            for light in &mut fitted.0 {
                light.position_radius.x -= shift_bevy.x;
                light.position_radius.y -= shift_bevy.y;
                light.position_radius.z -= shift_bevy.z;
            }
        }
        if let Some(buffers) = buffers.as_deref_mut() {
            crate::fitted_lights::shift_grid(buffers, -shift_bevy);
        }
        if let Some(fog_area) = res.fog_grid_area.as_deref_mut() {
            for spot in &mut fog_area.cone_spots {
                *spot -= shift_bevy;
            }
        }
    }

    // 5. Honest 1-frame TAA/DLSS temporal cut (`H2`).
    if let Some(cut) = res.temporal_cut.as_deref_mut() {
        cut.0 = true;
    }

    // 6. Update `AREA_LIGHTS`, `WATER_SDF_PARAMS`, and `RAIN_MAP_PARAMS`.
    if let Some(area) = res.area_lights.as_deref_mut() {
        if shift_bevy != Vec3::ZERO {
            if area.0.flash_at.w > 0.0 {
                area.0.flash_at.x -= shift_bevy.x;
                area.0.flash_at.y -= shift_bevy.y;
                area.0.flash_at.z -= shift_bevy.z;
            }
            if area.0.sun_pos_valid.w > 0.5 {
                area.0.sun_pos_valid.x -= shift_bevy.x;
                area.0.sun_pos_valid.y -= shift_bevy.y;
                area.0.sun_pos_valid.z -= shift_bevy.z;
            }
            let n = (area.0.count as usize).min(area.0.lights.len());
            for light in &mut area.0.lights[..n] {
                light.position_radius.x -= shift_bevy.x;
                light.position_radius.y -= shift_bevy.y;
                light.position_radius.z -= shift_bevy.z;
            }
        }
        area.0.world_origin = origin_bevy.extend(0.0);
        area.0.world_phase_xz = wrapped_phase;
        if let Some(buffers) = buffers.as_deref_mut() {
            area.upload(buffers);
        }
    }

    if let Some(water) = res.water_sdf.as_deref_mut()
        && shift_bevy != Vec3::ZERO
        && water.0.info.y > 0.5
    {
        water.0.bounds.x -= shift_bevy.x;
        water.0.bounds.y -= shift_bevy.z;
        water.0.info.x -= shift_bevy.y;
        if let Some(buffers) = buffers.as_deref_mut()
            && let Some(mut buf) = buffers.get_mut(&kjk_game::water_sdf::WATER_SDF_PARAMS)
        {
            kjk_game::shader_data::set(&mut buf, &water.0);
        }
    }

    if let Some(exposure) = res.rain_exposure.as_deref_mut() {
        exposure.set_origin(origin_bevy);
    }
    if let Some(rain) = res.rain_params.as_deref_mut()
        && shift_bevy != Vec3::ZERO
        && rain.0.info.z > 0.5
    {
        rain.0.bounds.x -= shift_bevy.x;
        rain.0.bounds.y -= shift_bevy.z;
        rain.0.extra.x += shift_bevy.y;
        if let Some(buffers) = buffers.as_deref_mut()
            && let Some(mut buf) = buffers.get_mut(&crate::rain::RAIN_MAP_PARAMS)
        {
            kjk_game::shader_data::set(&mut buf, &rain.0);
        }
    }
}

/// Bundled area-global resources updated ONLY by [`activate_area`] when the
/// primary cell changes (`B4`).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ActivateAreaState<'w, 's> {
    culling: Option<ResMut<'w, Culling>>,
    queries: Option<ResMut<'w, kjk_game::room_queries::RoomQueries>>,
    origin: Option<Res<'w, RenderOrigin>>,
    frames: Option<Res<'w, kjk_game::scene::ActiveFrameResolver>>,
    water_sdf: Option<ResMut<'w, ActiveWaterSdfParams>>,
    area_lights: Option<ResMut<'w, kjk_game::lights::AreaLights>>,
    primary_slot: Option<ResMut<'w, kjk_game::vram_pool::PrimaryStreamSlot>>,
    primary_ray_slot: Option<ResMut<'w, crate::ray_structures::PrimaryRaySlot>>,
    ledger: Option<ResMut<'w, kjk_game::vram_pool::CellVramLedger>>,
    pool: Option<Res<'w, kjk_game::vram_pool::AssetTexturePool>>,
    upload_queue: Option<Res<'w, crate::cell_streamer::CellUploadQueue>>,
    teardown_queue: Option<Res<'w, crate::cell_streamer::CellTeardownQueue>>,
    warmup_module: Option<ResMut<'w, kjk_game::pipelines::WarmupModule>>,
    material_animated: Option<ResMut<'w, crate::material::Animated>>,
    lighting_mode: Option<Res<'w, kjk_game::rolloff::LightingMode>>,
    visual_settings: Option<Res<'w, kjk_game::visual_settings::VisualSettings>>,
    ray_queries: Option<Res<'w, kjk_game::render_options::RayQueries>>,
    camera_flags: Query<
        'w,
        's,
        (Has<bevy::camera::Hdr>, &'static Msaa),
        kjk_game::lifecycle_view::SceneCamera,
    >,
    facts: Option<ResMut<'w, DumpFacts>>,
    /// The blades are no children of their cell's root.
    blades: Query<'w, 's, (Entity, &'static CellMember), With<Blade>>,
    lives: Option<ResMut<'w, LiveBlades>>,
    /// How many live blades each scene that the player left has.
    left_lives: Local<'s, Left<usize>>,
    for_now: Query<'w, 's, Entity, With<ForNow>>,
    parents: Query<'w, 's, &'static ChildOf>,
}

/// An entity of a cell, for `activate_area`: whether it sleeps, whether it is a
/// model, and whether it is a room that rays can meet.
type MemberRow = (
    Entity,
    &'static CellMember,
    Has<DormantCell>,
    Has<SceneModel>,
    Has<crate::ray_structures::RayRoom>,
);

/// Phase 2 of multi-cell mounting (`B4`): runs ONLY when `ActiveScenes` marks
/// a primary cell change (`replace_primary`, `promote_primary`, or
/// `evict_cell(primary)`). Moves `SceneRoot` uniquely to the primary cell's
/// root, toggles `DormantCell` + `Visibility` between primary and hidden
/// resident cells, and writes every area-wide global cleanly from the primary
/// cell's [`CellAreaData`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn activate_area(
    mut commands: Commands,
    mut scenes: ResMut<ActiveScenes>,
    mut primary_rev: ResMut<PrimarySceneRev>,
    mut msg_added: MessageWriter<CellAdded>,
    mut msg_removed: MessageWriter<CellRemoved>,
    mut msg_primary: MessageWriter<PrimaryCellChanged>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut cameras: Query<&mut Projection, kjk_game::lifecycle_view::SceneCamera>,
    cell_roots: Query<(Entity, &CellSceneRoot)>,
    cell_members: Query<MemberRow>,
    mut state: ActivateAreaState,
) {
    if scenes.has_pending_messages() {
        scenes.bypass_change_detection().flush_messages(
            &mut msg_added,
            &mut msg_removed,
            &mut msg_primary,
        );
    }
    if !scenes.needs_activate() {
        return;
    }
    let primary_cell = scenes.primary_cell();
    // The scene that was left is hidden at once, also while the one that comes
    // in has no entities yet. The models that views showed in it for a moment go
    // (`left_scenes`).
    let mut hidden_roots = BTreeSet::new();
    for (root, _) in (cell_roots.iter()).filter(|(_, root)| scenes.is_hidden(root.0)) {
        hidden_roots.insert(root);
        commands
            .entity(root)
            .try_remove::<SceneRoot>()
            .try_insert((Visibility::Hidden, DormantCell));
    }
    for (blade, _) in (state.blades.iter()).filter(|(_, member)| scenes.is_hidden(member.0)) {
        commands
            .entity(blade)
            .try_insert((Visibility::Hidden, DormantCell));
    }
    // Some of them are on a hook of a body, and not right under the root.
    for model in &state.for_now {
        let mut above = state.parents.iter_ancestors(model);
        if above.any(|parent| hidden_roots.contains(&parent)) {
            commands.entity(model).try_despawn();
        }
    }
    // Wait until the primary cell has been spawned by `spawn_cells` (`M2`):
    // do NOT bump `PrimarySceneRev` until activation actually runs.
    if let Some(p) = primary_cell
        && scenes
            .entry(p)
            .is_some_and(|e| matches!(e.state, CellRenderState::PendingSpawn { .. }))
    {
        return;
    }
    let rev_now = scenes.primary_rev();
    if primary_rev.0 != rev_now {
        primary_rev.0 = rev_now;
    }

    // The scene that comes in is shown.
    for (root, _) in (cell_roots.iter()).filter(|(_, root)| Some(root.0) == primary_cell) {
        commands
            .entity(root)
            .try_insert((SceneRoot, Visibility::Inherited))
            .try_remove::<DormantCell>();
    }
    for (blade, _) in (state.blades.iter()).filter(|(_, member)| Some(member.0) == primary_cell) {
        commands.entity(blade).try_insert(Visibility::Inherited);
    }
    // Views find the models by their index in the scene, so those of the scene
    // that was left must not be found any more. Its rooms must not cast a shadow
    // with ray tracing, for which it does not matter that the root is hidden.
    // `mark_hidden` marks the rest.
    let is_traced = state.ray_queries.as_deref().is_some_and(|q| q.traced);
    for (entity, member, is_dormant, is_model, is_ray_room) in &cell_members {
        let is_found = is_model || (is_traced && is_ray_room);
        if is_dormant && Some(member.0) == primary_cell {
            commands.entity(entity).try_remove::<DormantCell>();
        } else if is_found && !is_dormant && scenes.is_hidden(member.0) {
            commands.entity(entity).try_insert(DormantCell);
        }
    }

    if let Some(animated) = state.material_animated.as_deref_mut() {
        animated.forget();
    }

    let Some(primary_cell) = primary_cell else {
        scenes.mark_activated();
        return;
    };
    let Some(entry) = scenes.entry(primary_cell) else {
        scenes.mark_activated();
        return;
    };
    let loaded = entry.scene.as_ref();
    let slot = primary_cell.slot();

    if let Some(p) = state.primary_slot.as_deref_mut() {
        p.0 = slot;
    }
    if let Some(r) = state.primary_ray_slot.as_deref_mut() {
        r.0 = slot;
    }
    if let Some(ledger) = state.ledger.as_deref_mut() {
        // A cell that was the primary one and now waits hidden is unpinned,
        // so that video memory pressure can evict it.
        for (cell, other) in scenes.iter() {
            if *cell != primary_cell && other.state == CellRenderState::ResidentHidden {
                ledger.set_slot_pinned(cell.slot(), false);
            }
        }
        ledger.touch_slot(slot, true);
    }

    let mut made_lights: Option<Arc<crate::fitted_lights::Prebuilt>> = None;
    if let Some(area) = &entry.area_data {
        let origin_bevy = state
            .origin
            .as_deref()
            .map_or(Vec3::ZERO, RenderOrigin::origin_bevy);
        // Exact shifted render-space offset for this cell (`cell_root_xform`,
        // `H2`, `Seam 1`), applied ONCE to every module-space area resource.
        let default_origin = RenderOrigin::default();
        let origin_ref = state.origin.as_deref().unwrap_or(&default_origin);
        let default_frames = kjk_game::scene::ActiveFrameResolver::default();
        let frames_ref = state.frames.as_deref().unwrap_or(&default_frames);
        let root_xf = cell_root_xform(entry.frame, entry.origin_mm, origin_ref, frames_ref)
            .unwrap_or(CellRootXform::IDENTITY);
        debug_assert_eq!(
            root_xf.frame_rotation,
            Quat::IDENTITY,
            "activate_area axis-aligned bounds require identity frame_rotation"
        );
        let cell_offset_bevy = root_xf.translation;
        if let Some(culling) = state.culling.as_deref_mut() {
            *culling = area.culling.clone();
            if cell_offset_bevy != Vec3::ZERO {
                culling.shift_origin(-cell_offset_bevy);
            }
            if let Some(queries) = state.queries.as_deref_mut() {
                queries.reset(culling.bounds());
                if cell_offset_bevy != Vec3::ZERO {
                    queries.shift_origin(-cell_offset_bevy);
                }
            }
        }
        if let Some(warmup_module) = state.warmup_module.as_deref_mut()
            && let Some(module) = &area.warmup_module
        {
            warmup_module.0 = Some(module.clone());
        }
        // Water SDF (`WATER_SDF`, `WATER_SDF_PARAMS`)
        let (sdf_img, mut sdf_params) = match &loaded.water_sdf {
            Some((img, params)) => (img.clone(), *params),
            None => kjk_game::water_sdf::build_area_water_sdf(loaded),
        };
        if sdf_params.info.y > 0.5 && cell_offset_bevy != Vec3::ZERO {
            sdf_params.bounds.x += cell_offset_bevy.x;
            sdf_params.bounds.y += cell_offset_bevy.z;
            sdf_params.info.x += cell_offset_bevy.y;
        }
        if let Some(water) = state.water_sdf.as_deref_mut() {
            water.0 = sdf_params;
        }
        let _ = images.insert(&kjk_game::water_sdf::WATER_SDF, sdf_img);
        if let Some(mut buf) = buffers.get_mut(&kjk_game::water_sdf::WATER_SDF_PARAMS) {
            kjk_game::shader_data::set(&mut buf, &sdf_params);
        }
        // Keep `AreaLights` origin uniforms synced on activation.
        if let Some(area_lights) = state.area_lights.as_deref_mut() {
            area_lights.0.world_origin = origin_bevy.extend(0.0);
            area_lights.0.world_phase_xz = state
                .origin
                .as_deref()
                .map_or(Vec4::ZERO, RenderOrigin::wrapped_phase_bevy);
        }
        // ClearColor & AreaFogColor
        let rgb = area.fog_color;
        commands.insert_resource(AreaFogColor(rgb));
        commands.insert_resource(ClearColor(Color::srgb(rgb[0], rgb[1], rgb[2])));
        // Camera far plane
        kjk_game::scene_camera::apply_area_far_plane(loaded, &mut cameras);

        // Lighting mode, fitted lights grid & RT direct / compute shadow ray shader keys
        // (updated before `WarmupStart` so `CameraPipelineKey` and stand-ins warm the exact variants).
        let fitted_before = kjk_game::light_mode::in_shaders();
        let rt_direct_before = kjk_game::render_options::rt_direct_in_shaders();
        let compute_shadows_before = kjk_game::render_options::compute_shadow_rays_in_shaders();
        kjk_game::light_mode::note_scene_mode(loaded.lighting_mode);
        if let Some(lighting) = state.lighting_mode.as_deref() {
            let traced = state.ray_queries.as_deref().is_some_and(|q| q.traced);
            let active_visual = kjk_game::visual_settings::active(state.visual_settings.as_deref());
            let rt_direct = kjk_game::rolloff::rt_direct_active_for(
                *lighting,
                loaded.baked,
                traced,
                active_visual.rt_direct,
            );
            kjk_game::render_options::set_rt_direct_in_shaders(rt_direct);
            let (cam_hdr, cam_msaa_off) = state
                .camera_flags
                .iter()
                .next()
                .map(|(hdr, msaa)| (hdr, *msaa == Msaa::Off))
                .unwrap_or((lighting.enhanced(), true));
            let compute_shadows = kjk_game::render_options::compute_shadow_rays_active_for(
                traced,
                lighting.enhanced(),
                kjk_game::light_mode::in_shaders(),
                kjk_game::shadows::shadow_debug_active(),
                cam_hdr,
                cam_msaa_off,
            );
            kjk_game::render_options::set_compute_shadow_rays_in_shaders(compute_shadows);
        }
        if kjk_game::light_mode::in_shaders() != fitted_before
            || kjk_game::render_options::rt_direct_in_shaders() != rt_direct_before
            || kjk_game::render_options::compute_shadow_rays_in_shaders() != compute_shadows_before
        {
            for _ in materials.iter_mut() {}
        }
        if kjk_game::light_mode::wanted_in_rt_mode(loaded.lighting_mode, loaded.baked) {
            let prebuilt = (loaded.builds.shared::<crate::fitted_lights::Prebuilt>())
                .filter(|_| loaded.lit && std::env::var_os("KJK_FITTED_DUMP").is_none())
                .unwrap_or_else(|| {
                    let fitted = if loaded.lit {
                        crate::fitted_lights::lights(loaded)
                    } else {
                        Vec::new()
                    };
                    info!("KJK_FITTED_LIGHTS: {} lights", fitted.len());
                    let made = Arc::new(crate::fitted_lights::prebuild_from_lights(
                        loaded,
                        &area.culling.fight,
                        &fitted,
                    ));
                    made_lights = Some(Arc::clone(&made));
                    made
                });
            let mut placed = prebuilt.placed.clone();
            for light in &mut placed {
                light.position_radius += cell_offset_bevy.extend(0.0);
            }
            crate::fitted_lights::fill_grid(&mut buffers, prebuilt.grid.clone(), cell_offset_bevy);
            kjk_game::light_mode::note_grid(true);
            commands.insert_resource(crate::volumetrics::FittedVolumeLights(placed));
        } else {
            commands.insert_resource(crate::volumetrics::FittedVolumeLights::default());
            if kjk_game::light_mode::note_grid(false) {
                crate::fitted_lights::clear_grid(&mut buffers);
            }
        }

        // Every blade is out until a view lights it. A scene that the player
        // comes back to also has the blades that the views added to it.
        let mut blades = (state.lives.as_ref()).map_or(0, |lives| lives.0.len());
        state.left_lives.follow(&mut blades, Some(&*scenes), true);
        let lives = LiveBlades(vec![LiveBlade::default(); blades.max(area.blades_count)]);
        commands.insert_resource(lives);
        let mut shifted_lights = area.lights.clone();
        if cell_offset_bevy != Vec3::ZERO {
            for light in &mut shifted_lights {
                light.position_radius.x += cell_offset_bevy.x;
                light.position_radius.y += cell_offset_bevy.y;
                light.position_radius.z += cell_offset_bevy.z;
            }
        }
        commands.insert_resource(SceneLights {
            all: shifted_lights,
            rooms: area.light_rooms.clone(),
            active: None,
        });
        commands.insert_resource(kjk_game::shadows::RoomSurfaces(area.room_surfaces.clone()));

        if let Some(facts) = state.facts.as_deref_mut() {
            if let Some(scene_facts) = &area.scene_facts {
                facts.0.insert("scene".into(), scene_facts.clone());
            }
            facts.0.insert(
                "uv_scrolling".into(),
                serde_json::json!(area.uv_scrolling_count),
            );
            facts
                .0
                .insert("flipbooks".into(), serde_json::json!(area.flipbooks_count));
            facts
                .0
                .insert("blades".into(), serde_json::json!(area.blades_count));
            if let Some(cutout_facts) = &area.cutout_mips_facts {
                facts.0.insert("cutout_mips".into(), cutout_facts.clone());
            }
            facts.0.insert(
                "effects".into(),
                serde_json::json!(loaded.effects.items.len()),
            );
            if let Some(timing) = &area.spawn_timing_facts {
                facts.0.insert("spawn_timing".into(), timing.clone());
            }
            if let Some(pool) = state.pool.as_deref() {
                facts.0.insert("texture_pool".into(), pool.facts_json());
                if let Some(ledger) = state.ledger.as_deref() {
                    facts
                        .0
                        .insert("vram_ledger".into(), ledger.facts_json(pool));
                }
            }
            if let Some(queue) = state.upload_queue.as_deref() {
                facts.0.insert("upload_queue".into(), queue.facts_json());
            }
            if let Some(teardown) = state.teardown_queue.as_deref() {
                facts
                    .0
                    .insert("teardown_queue".into(), teardown.facts_json());
            }
        }
    }
    // The lights are found from the pixels of the lightmaps, and those are gone
    // when the player comes back to the scene (`forget_scene_textures`).
    if let Some(made) = made_lights
        && let Some(loaded) = (scenes.entry_mut(primary_cell)).and_then(|entry| entry.scene_mut())
    {
        loaded.builds.insert(made);
    }
    scenes.mark_activated();
}

/// The most members of hidden cells that [`mark_hidden`] marks in one frame.
const MARKS: usize = 256;

/// Marks the members that [`activate_area`] did not mark in the cells that the
/// player left, some in each frame. The frame that shows another cell is
/// shorter then. The root of a hidden cell is hidden already, so nothing of it
/// is drawn meanwhile.
pub(crate) fn mark_hidden(
    mut commands: Commands,
    scenes: Res<ActiveScenes>,
    awake: Query<(Entity, &CellMember), Without<DormantCell>>,
    mut marked: Local<Option<u64>>,
) {
    let rev = Some(scenes.primary_rev());
    if *marked == rev || scenes.needs_activate() {
        return;
    }
    let mut rest = (awake.iter())
        .filter(|(_, member)| scenes.is_hidden(member.0))
        .peekable();
    if rest.peek().is_none() {
        *marked = rev;
    }
    for (entity, _) in rest.take(MARKS) {
        commands.entity(entity).try_insert(DormantCell);
    }
}

/// Makes every camera that draws into a resized image take the image's new
/// size in the frame it was resized. A headless run draws into an image,
/// and the console's `size` command resizes it.
///
/// Bevy works a camera's size out again when its projection changes, or a
/// frame after its image changes, since it reads the image's change only
/// after it has sized the cameras. The scene camera's projection changes
/// every frame, so it took the new size at once, while the fade's camera
/// and the HUD's kept the old size for one frame. Bevy shares one depth
/// texture, and one of each prepass texture, between the cameras of a
/// target. Whichever camera comes first makes them at its size. When that
/// was a camera with the old size, the scene camera drew a new-sized frame
/// against old-sized depth and normals, and the frame failed validation.
/// Touching each such camera's projection makes Bevy size it again now.
fn follow_resized_images(
    images: Res<Assets<Image>>,
    mut cameras: Query<(&Camera, &RenderTarget, &mut Projection)>,
) {
    for (camera, target, mut projection) in &mut cameras {
        let RenderTarget::Image(image) = target else {
            continue;
        };
        let Some(size) = images.get(&image.handle).map(Image::size) else {
            continue;
        };
        if camera.physical_target_size().is_some_and(|now| now != size) {
            projection.set_changed();
        }
    }
}

/// What every camera leaves out of Bevy's renderer: light clusters (see
/// `ScenePlugin::finish`), and GPU culling with its indirect draws
/// (`NoIndirectDrawing`; the meshes are still culled on the CPU, and still
/// built on the GPU). The culling's per-view compute, bind groups and
/// indirect buffers cost the render app 4 to 9 ms a frame (more the more
/// views: each overlay camera, each shadow map) for nothing a frame here
/// draws less of; the frames are the same.
fn lean_camera(add: On<Add<Camera>>, mut commands: Commands) {
    commands
        .entity(add.entity)
        .insert((ClusterConfig::None, NoIndirectDrawing));
}

/// The lights that come and go beside the scene's own, as `pick_lights`
/// takes them: carried, bodies', shots', blades' and the powers'.
type MovingLights<'w> = (
    Res<'w, CarriedLights>,
    Res<'w, BodyLights>,
    Res<'w, kjk_game::blaster_view::ShotLights>,
    Res<'w, BladeLights>,
    Option<Res<'w, kjk_game::scene::ForceLights>>,
);

/// Chooses the lights as reone does: up to `MAX_LIGHTS` lights nearest
/// the camera, each within its radius plus `LIGHT_RADIUS_BIAS`, a fight's
/// (`LIGHT_COMBAT`) before the rest. When the
/// set changes the materials' shared list (`AREA_LIGHTS`) is written anew.
fn pick_lights(
    cameras: Query<Ref<Transform>, With<FlyCamera>>,
    (scene, culling, origin): (PrimaryScene, Res<Culling>, Option<Res<RenderOrigin>>),
    lights: Option<ResMut<SceneLights>>,
    (carried, bodies, shots, blades, powers): MovingLights,
    (mut buffers, mut area): (
        ResMut<Assets<ShaderBuffer>>,
        ResMut<kjk_game::lights::AreaLights>,
    ),
    (mut facts, mut picked, mut names, mut last_rev): (
        ResMut<DumpFacts>,
        Local<Option<Picked>>,
        Local<RoomNames>,
        Local<u64>,
    ),
) {
    if scene.changed_since(&mut last_rev)
        && let Some(loaded) = scene.get()
    {
        *names = loaded.rooms.iter().map(|room| room.name.clone()).collect();
    }
    if facts.wanted()
        && let Some(picked) = picked.take()
    {
        facts.0.insert("lighting".into(), picked.fact());
    }
    let Some(mut lights) = lights else { return };
    let Ok(camera) = cameras.single() else { return };
    let powers_changed = powers.as_ref().is_some_and(|powers| powers.is_changed());
    let powers = powers.as_deref().map_or(&[][..], |powers| &powers.0[..]);
    let moved = carried.is_changed()
        || bodies.is_changed()
        || shots.is_changed()
        || blades.is_changed()
        || powers_changed;
    if !camera.is_changed() && !moved && lights.active.is_some() {
        return;
    }
    let eye = camera.translation;
    // The scene's lights, then the carried ones, by one index.
    let all: Vec<GpuLight> = (lights.all.iter())
        .chain(&carried.0)
        .chain(&bodies.0)
        .chain(&shots.0)
        .chain(&blades.0)
        .chain(powers)
        .copied()
        .collect();
    let mut near: Vec<(usize, f32)> = all
        .iter()
        .enumerate()
        .filter_map(|(index, light)| {
            let distance2 = light.position_radius.truncate().distance_squared(eye);
            let reach = light.position_radius.w + LIGHT_RADIUS_BIAS;
            (distance2 < reach * reach).then_some((index, distance2))
        })
        .collect();
    // A fight's lights first: they come and go in a moment, and a lit
    // area's own would crowd them out. Suns come next so distant area suns
    // are not evicted by nearby local lamps. Animated room/placeable lamps
    // (`kind.w != 0`) rank alongside ordinary lamps so they never crowd out
    // real fight lights or suns, then get grouped with leading `LIGHT_COMBAT`
    // entries in `active` so `LightList::combat_light_count` stays contiguous.
    let combat = |index: usize| all[index].kind.z == kjk_game::lights::LIGHT_COMBAT;
    let priority_combat = |index: usize| {
        combat(index) && all[index].kind.w != kjk_game::lights::LIGHT_SOURCE_ROOM_ANIMATED
    };
    let sun = |index: usize| {
        all[index].kind.x == 0 && all[index].position_radius.w >= kjk_game::shadows::SUN_RADIUS
    };
    near.sort_by(|a, b| {
        let rank = |index: usize, d2: f32| d2.sqrt() - all[index].position_radius.w;
        (!priority_combat(a.0))
            .cmp(&!priority_combat(b.0))
            .then((!sun(a.0)).cmp(&!sun(b.0)))
            .then(rank(a.0, a.1).total_cmp(&rank(b.0, b.1)))
    });
    let mut active: Vec<usize> = near
        .iter()
        .take(MAX_LIGHTS)
        .map(|(index, _)| *index)
        .collect();
    active.sort_by_key(|&index| !combat(index));
    if lights.active.as_ref() == Some(&active) && !moved {
        return;
    }
    // The flash stays as the lightning left it, and the lighting and visual scales
    // stay as the options set them (`rolloff`).
    let flash = (area.0.flash_at, area.0.flash_colour);
    let enhanced = area.0.enhanced;
    let visual_scales = area.0.visual_scales;
    let dark_room_light = area.0.sun_color.w;
    // A fight's light keeps out of the rooms not linked with its own. Each
    // fight's light's room is looked up once, and both the list and the
    // facts use it.
    let rooms = scene.get().map_or(&[][..], |loaded| &loaded.rooms[..]);
    let room_of = |index: usize| {
        let at = to_game_world(all[index].position_radius.truncate(), origin.as_deref());
        culling.fight.room_of(rooms, at)
    };
    let fight_rooms: Vec<(usize, Option<usize>)> = (0..all.len())
        .filter(|index| combat(*index))
        .map(|index| (index, room_of(index)))
        .collect();
    let room_at = |index: usize| {
        fight_rooms
            .iter()
            .find(|(fight, _)| *fight == index)
            .and_then(|(_, room)| *room)
    };
    area.0 = LightList::of(active.iter().map(|index| {
        let mut light = all[*index];
        // A fight's light is in the room it flies through. An area's light
        // is in the room whose model holds it, and it keeps its shadows out
        // of the rooms not linked with that room. The sun is in none.
        let here = if combat(*index) {
            room_at(*index)
        } else {
            lights.rooms.get(*index).copied().flatten()
        };
        if let Some(here) = here.filter(|_| light.position_radius.w < kjk_game::shadows::SUN_RADIUS)
        {
            light.unseen = culling.fight.unseen(here);
        }
        light
    }));
    (area.0.flash_at, area.0.flash_colour) = flash;
    area.0.enhanced = enhanced;
    area.0.visual_scales = visual_scales;
    area.0.sun_color.w = dark_room_light;
    area.0.world_origin = origin
        .as_deref()
        .map_or(Vec3::ZERO, RenderOrigin::origin_bevy)
        .extend(0.0);
    area.0.world_phase_xz = origin
        .as_deref()
        .map_or(Vec4::ZERO, RenderOrigin::wrapped_phase_bevy);
    // When tiled combat lights are active and combat lights are present,
    // `update_tile_lights` (in PostUpdate, before asset extraction) projects
    // them into `tile_masks` and uploads `area` once. Skip the redundant first
    // upload here.
    if !kjk_game::render_options::tiled_lights_enabled() || area.0.light_masks.x == 0 {
        area.upload(&mut buffers);
    }
    let round = |x: f32| (x * 100.0).round() / 100.0;
    let fights = fight_rooms.iter().map(|&(index, room)| {
        let light = all[index];
        let at = to_game_world(light.position_radius.truncate(), origin.as_deref());
        let unseen: u32 = room.map_or(0, |here| {
            culling
                .fight
                .unseen(here)
                .to_array()
                .map(u32::count_ones)
                .iter()
                .sum()
        });
        FightLight {
            at: at.to_array().map(round),
            strength: round(light.color_multiplier.w),
            picked: active.contains(&index),
            room,
            unseen,
        }
    });
    let pick = Picked {
        candidates: near.len(),
        active: active.len(),
        carried: carried.0.len() + bodies.0.len() + shots.0.len() + blades.0.len() + powers.len(),
        combat: active.iter().filter(|index| combat(**index)).count(),
        fights: fights.collect(),
        rooms: names.clone(),
    };
    if facts.wanted() {
        facts.0.insert("lighting".into(), pick.fact());
        *picked = None;
    } else {
        *picked = Some(pick);
    }
    lights.active = Some(active);
}

struct Picked {
    candidates: usize,
    active: usize,
    carried: usize,
    combat: usize,
    fights: Vec<FightLight>,
    rooms: RoomNames,
}

type RoomNames = std::sync::Arc<[String]>;

struct FightLight {
    at: [f32; 3],
    strength: f32,
    picked: bool,
    room: Option<usize>,
    unseen: u32,
}

impl Picked {
    fn fact(&self) -> serde_json::Value {
        let fights = self.fights.iter().map(|light| {
            let [x, y, z] = light.at;
            let room = light.room.and_then(|room| self.rooms.get(room));
            serde_json::json!([x, y, z, light.strength, light.picked, room, light.unseen])
        });
        serde_json::json!({
            "candidates": self.candidates,
            "active": self.active,
            "carried": self.carried,
            "combat": self.combat,
            "combat_lights": fights.collect::<Vec<_>>(),
        })
    }
}

/// Projects active combat lights in `AREA_LIGHTS` into the main camera's
/// `32x18` screen-space tile bitmask grid (`LightList::tile_masks`). Runs
/// after `TransformSystems::Propagate` and before `AssetEventSystems`, doing
/// zero work when no combat lights are present.
fn update_tile_lights(
    cameras: Query<(&Camera, &GlobalTransform, &Projection), With<FlyCamera>>,
    area: Option<ResMut<kjk_game::lights::AreaLights>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(mut area) = area else { return };
    if !kjk_game::render_options::tiled_lights_enabled() || area.0.light_masks.x == 0 {
        if area.0.tile_viewport != Vec4::ZERO {
            area.0.tile_viewport = Vec4::ZERO;
            area.upload(&mut buffers);
        }
        return;
    }
    let Ok((camera, transform, projection)) = cameras.single() else {
        if area.is_changed() {
            area.upload(&mut buffers);
        }
        return;
    };
    let Some(rect) = camera.physical_viewport_rect() else {
        if area.is_changed() {
            area.upload(&mut buffers);
        }
        return;
    };
    let size = rect.size();
    if size.x == 0 || size.y == 0 {
        if area.is_changed() {
            area.upload(&mut buffers);
        }
        return;
    }
    let viewport = Vec4::new(
        rect.min.x as f32,
        rect.min.y as f32,
        size.x as f32,
        size.y as f32,
    );
    let view_from_world = transform.to_matrix().inverse();
    let proj = projection.get_clip_from_view();
    area.0.update_tiles(view_from_world, proj, viewport);
    area.upload(&mut buffers);
}

/// A surface's scrolling texture, as reone has it: the offset moves by
/// `250 × direction` per second and wraps to [0, 1). Computed from the
/// animation time rather than stepped, so a held time gives the same frame.
fn scroll_uvs(
    time: Res<Time>,
    held: Res<AnimationTime>,
    mut moving: ResMut<AnimatedMaterials>,
    (mut materials, mut animated): (
        ResMut<Assets<OdysseyMaterial>>,
        ResMut<crate::material::Animated>,
    ),
) {
    moving.prune(&materials);
    animated.prune(&materials);
    let seconds = animation_seconds(&time, &held);
    for &(_, handle, dir) in &moving.scrolling {
        let offset = UV_ANIMATION_SPEED * dir * seconds;
        let offset = offset - offset.floor();
        // Past the slots, the material itself.
        if !animated.scroll(handle, offset, &mut materials)
            && materials
                .get(handle)
                .is_some_and(|material| material.params.uv_offset != offset)
            && let Some(mut material) = materials.get_mut(handle)
        {
            material.params.uv_offset = offset;
        }
    }
}

/// Binary-alpha `OpaqueAlpha -> Cutout` promotion applied inside `scene::surface_at`
/// after `weapon_surface` and `worn_surface`, strictly under Enhanced lighting and never
/// for fading meshes' `whole` material.
pub(crate) fn promoted_surface(
    surface: Surface,
    (hint, skinned, alpha, fading, enhanced): (u32, bool, f32, bool, bool),
    diffuse: Option<&TextureFacts>,
) -> Surface {
    if surface == Surface::OpaqueAlpha
        && enhanced
        && !fading
        && kjk_game::render_options::binary_cutout_enabled()
        && !skinned
        && hint <= 1
        && alpha >= 1.0
        && diffuse.is_some_and(|f| {
            f.binary_alpha && f.bumpmap.is_none() && !f.decal && f.water_alpha.is_none()
        })
    {
        Surface::Cutout
    } else {
        surface
    }
}

/// Rebuilds mode-swapped materials in place (with lazy cutout diffuse variant
/// upload/release so inactive cutout textures stay out of GPU memory) and
/// re-specializes shader keys when `LightingMode` or `RayQueries::traced` changes.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn sync_lighting_mode_materials(
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    queries: Option<Res<kjk_game::render_options::RayQueries>>,
    scenes: Option<Res<ActiveScenes>>,
    cameras: Query<(Has<bevy::camera::Hdr>, &Msaa), kjk_game::lifecycle_view::SceneCamera>,
    mut moving: ResMut<AnimatedMaterials>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut last_state: Local<Option<(bool, bool, bool, bool)>>,
) {
    let Some(lighting) = lighting else { return };
    let enhanced = lighting.enhanced();
    let traced = queries.as_deref().is_some_and(|q| q.traced);
    let baked =
        kjk_game::light_mode::baked_or_expected(scenes.as_deref().and_then(ActiveScenes::primary));
    let active_visual = kjk_game::visual_settings::active(visual.as_deref());
    let rt_direct =
        kjk_game::rolloff::rt_direct_active_for(*lighting, baked, traced, active_visual.rt_direct);
    let fitted = kjk_game::light_mode::in_shaders();
    let shadow_debug = kjk_game::shadows::shadow_debug_active();
    let compute_shadows_for = |hdr: bool, msaa_off: bool| {
        kjk_game::render_options::compute_shadow_rays_active_for(
            traced,
            enhanced,
            fitted,
            shadow_debug,
            hdr,
            msaa_off,
        )
    };
    // Between a pre-warm and its scene no camera draws, and the pre-warm's
    // shaders stay the ones the scene needs, unless the player has changed
    // the settings since.
    let compute_shadows = if cameras.is_empty() {
        kjk_game::render_options::compute_shadow_rays_in_shaders()
            && compute_shadows_for(true, true)
    } else {
        cameras
            .iter()
            .any(|(hdr, msaa)| compute_shadows_for(hdr, *msaa == Msaa::Off))
    };
    let prev = *last_state;
    if prev == Some((enhanced, traced, rt_direct, compute_shadows)) {
        return;
    }
    *last_state = Some((enhanced, traced, rt_direct, compute_shadows));
    kjk_game::rolloff::set_enhanced_in_shaders(enhanced);
    kjk_game::render_options::set_traced_in_shaders(traced);
    kjk_game::render_options::set_rt_direct_in_shaders(rt_direct);
    kjk_game::render_options::set_compute_shadow_rays_in_shaders(compute_shadows);
    if let Some((was_enhanced, _, _, _)) = prev
        && was_enhanced != enhanced
    {
        for entry in &mut moving.mode_swapped {
            let cell_scene = scenes.as_deref().and_then(|s| {
                if entry.cell != RenderCell::NONE {
                    s.get(entry.cell)
                } else {
                    s.primary()
                }
            });
            let shared = cell_scene.map(|s| &s.images);
            if let Some((ref name, ref fallback)) = entry.rescaled_diffuse {
                let stock = cell_scene
                    .and_then(|s| s.textures.get(name))
                    .filter(|t| t.has_pixels())
                    .or(fallback.as_deref());
                if let Some(stock) = stock {
                    let (handles, _) =
                        reserve_variant(shared, (name, stock), u8::from(enhanced), &mut *images);
                    fill_variant(stock, enhanced, &handles, &mut *images);
                    let (handle, fb) = handles;
                    if enhanced {
                        entry.enhanced.base = Some(handle);
                        entry.classic.base = None;
                        entry.enhanced_flipbook = fb;
                        entry.classic_flipbook = None;
                    } else {
                        entry.classic.base = Some(handle);
                        entry.enhanced.base = None;
                        entry.classic_flipbook = fb;
                        entry.enhanced_flipbook = None;
                    }
                }
            }
            let wanted = if enhanced {
                &entry.enhanced
            } else {
                &entry.classic
            };
            if let Some(mut mat) = materials.get_mut(entry.id) {
                *mat = wanted.clone();
            }
        }
        let updates: Vec<_> = moving
            .mode_swapped
            .iter()
            .map(|entry| {
                let fb = if enhanced {
                    entry.enhanced_flipbook.clone()
                } else {
                    entry.classic_flipbook.clone()
                };
                (entry.cell, entry.id, fb)
            })
            .collect();
        for (cell, id, fb) in updates {
            moving.flipbooks.retain(|(_, fid, ..)| *fid != id);
            if let Some((frames, fps)) = fb {
                moving.flipbooks.push((cell, id, frames, fps));
            }
        }
    }
    // Touch materials so `OdysseyKey::{enhanced, traced, a2c}` re-specializes in-frame.
    for (_, _) in materials.iter_mut() {}
}

/// Diffuse flip-books. Neither reference animates a diffuse flip-book;
/// this uses the timing of reone's bump-map cycle: the
/// cycle lasts `frames / fps`, and the frame is
/// `round((frames - 1) × time / length)`.
fn cycle_flipbooks(
    time: Res<Time>,
    held: Res<AnimationTime>,
    moving: Res<AnimatedMaterials>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    (mut facts, dump_due): (ResMut<console::DumpFacts>, Res<console::DumpDue>),
) {
    if dump_due.0 {
        let (scrolling, flipbooks) = moving.counts();
        facts.0.insert(
            "animated_materials".into(),
            serde_json::json!({ "scrolling": scrolling, "flipbooks": flipbooks }),
        );
    }
    for &(_, handle, ref frames, fps) in &moving.flipbooks {
        let frame = flipbook_frame(frames.len(), fps, animation_seconds(&time, &held));
        let wanted = &frames[frame];
        if materials
            .get(handle)
            .is_some_and(|material| material.base.as_ref() != Some(wanted))
            && let Some(mut material) = materials.get_mut(handle)
        {
            material.base = Some(wanted.clone());
        }
    }
}

/// A live blade's state from frame to frame: its length, and where it
/// was the last frames, for its trail.
#[derive(Default)]
struct Live {
    ignition: asset_ja::Ignition,
    recent: std::collections::VecDeque<kjk_game::viewer::TrailKey>,
}

/// The longest a trail segment lives (ms; a special's 2000 / 5).
const LONGEST_TRAIL_MS: f32 = 400.0;

impl Live {
    /// The blade's length (units) this frame, at `seconds`, toward `full`
    /// lit or 0 out.
    fn length(&mut self, lit: bool, seconds: f32, full: f32) -> f32 {
        let target = if lit { full } else { 0.0 };
        self.ignition.frame(seconds * 1000.0, target, full);
        self.ignition.length
    }

    /// Adds the blade's place this frame to the trail (one key per frame,
    /// as the cgame adds one) and drops the segments gone by.
    fn trail(&mut self, key: kjk_game::viewer::TrailKey) {
        if self.recent.back().is_some_and(|last| last.time >= key.time) {
            return;
        }
        self.recent.push_back(key);
        let gone = key.time - LONGEST_TRAIL_MS / 1000.0;
        while self.recent.len() > 2 && self.recent[1].time < gone {
            self.recent.pop_front();
        }
    }
}

/// A saber blade grown from its hilt each frame.
#[derive(Component)]
struct Blade {
    /// Its index in `LoadedScene::blades`.
    spec: usize,
    /// For a live blade, its state.
    live: Option<Live>,
    /// True for a non-lightsaber melee slash VFX (`BladeSpec::trail_only`).
    trail_only: bool,
    hilt: Entity,
    /// In the hilt's space (metres).
    origin: Vec3,
    dir: Vec3,
    length: f32,
    radius: f32,
    glow: QuadList,
    core: QuadList,
    /// (seconds, [Quake units, 0, 0]) keys, as `sample_position` reads
    /// them; empty for always `length`.
    extend: Vec<(f32, [f32; 3])>,
    period: f32,
    trail: Vec<kjk_game::viewer::TrailKey>,
    trail_quads: QuadList,
    /// The trail's second shader stage, which Jedi Academy draws untinted
    /// as the white core of the trail.
    trail_core: Option<QuadList>,
    trail_color: [f32; 3],
    /// Seconds of the period the blade is drawn in; empty for always.
    shown: Vec<(f32, f32)>,
    /// Whether the glow and core meshes (or the shipped blade's), and the
    /// trail's, hold nothing now (so a blade that stays hidden is not
    /// rebuilt every frame).
    glow_empty: bool,
    trail_empty: bool,
    glow_entities: Vec<Entity>,
    trail_entities: Vec<Entity>,
    /// The blade its mod ships, drawn instead of the glow and core
    /// (`BladeSpec::meshes`); empty for JA's.
    shipped: Vec<Shipped>,
    /// How far the shipped blade's core reaches (`BladeSpec::reach`).
    reach: f32,
    /// The core and the glow drawn as tubes (`saber_capsule`), in place of
    /// JA's glow sprites and core quad. It is empty when the blade draws
    /// those.
    capsule: Vec<CapsulePart>,
}

/// One tube of a blade drawn by `saber_capsule`.
struct CapsulePart {
    part: crate::saber_capsule::Part,
    entity: Entity,
    material: Handle<crate::saber_capsule::CapsuleMaterial>,
}

/// The bounds of `saber_capsule::unit_box`.
const UNIT_BOX: bevy::camera::primitives::Aabb = bevy::camera::primitives::Aabb {
    center: bevy::math::Vec3A::ZERO,
    half_extents: bevy::math::Vec3A::ONE,
};

/// One mesh of a blade a mod ships: its vertices in the hilt's space, and
/// the mesh asset each frame writes where the hilt holds them.
struct Shipped {
    mesh: Handle<Mesh>,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Shipped {
    /// Returns a vertex-transformed world-aligned blade mesh stretched to `stretch`
    /// length, from `origin` along `dir` (the hilt's space), centered around
    /// `center` in Bevy world space so the entity's transform holds its midpoint.
    fn mesh(
        &self,
        hilt: &GlobalTransform,
        (origin, dir): (Vec3, Vec3),
        stretch: f32,
        center: Vec3,
    ) -> Mesh {
        let positions: Vec<[f32; 3]> = (self.positions.iter())
            .map(|&p| {
                let along = (p - origin).dot(dir);
                (hilt.transform_point(p + dir * along * (stretch - 1.0)) - center).to_array()
            })
            .collect();
        let normals: Vec<[f32; 3]> = (self.normals.iter())
            .map(|&n| {
                (hilt.affine().transform_vector3(n))
                    .normalize_or_zero()
                    .to_array()
            })
            .collect();
        let count = positions.len();
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0f32; 2]; count]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; count]);
        mesh.insert_indices(Indices::U32(self.indices.clone()));
        mesh
    }

    /// Updates `asset` in-place when its position and normal buffers already match
    /// this shipped blade part, falling back to [`Self::mesh`] on first build or resize.
    fn write_mesh(
        &self,
        asset: &mut Mesh,
        hilt: &GlobalTransform,
        (origin, dir): (Vec3, Vec3),
        stretch: f32,
        center: Vec3,
    ) {
        let same_layout = matches!(
            asset.attribute(Mesh::ATTRIBUTE_POSITION),
            Some(VertexAttributeValues::Float32x3(v)) if v.len() == self.positions.len()
        ) && matches!(
            asset.attribute(Mesh::ATTRIBUTE_NORMAL),
            Some(VertexAttributeValues::Float32x3(v)) if v.len() == self.normals.len()
        );
        if !same_layout {
            *asset = self.mesh(hilt, (origin, dir), stretch, center);
            return;
        }
        if let Some(VertexAttributeValues::Float32x3(positions)) =
            asset.attribute_mut(Mesh::ATTRIBUTE_POSITION)
        {
            for (dst, &p) in positions.iter_mut().zip(&self.positions) {
                let along = (p - origin).dot(dir);
                *dst =
                    (hilt.transform_point(p + dir * along * (stretch - 1.0)) - center).to_array();
            }
        }
        if let Some(VertexAttributeValues::Float32x3(normals)) =
            asset.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
        {
            for (dst, &n) in normals.iter_mut().zip(&self.normals) {
                *dst = hilt
                    .affine()
                    .transform_vector3(n)
                    .normalize_or_zero()
                    .to_array();
            }
        }
    }
}

/// A model moving on its own: its transform at times (seconds), within a
/// period.
#[derive(Component)]
struct FollowPath {
    keys: Vec<(f32, Vec3, Quat)>,
    period: f32,
}

/// A model shown only within these (from, to) seconds of each period.
#[derive(Component)]
struct ShownDuring {
    ranges: Vec<(f32, f32)>,
    period: f32,
}

fn show_during(
    time: Res<Time>,
    held: Res<AnimationTime>,
    mut models: Query<(&ShownDuring, &mut Visibility), Without<DormantCell>>,
) {
    let seconds = animation_seconds(&time, &held);
    for (shown, mut visibility) in &mut models {
        let at = within(seconds, shown.period);
        let on = shown.ranges.iter().any(|&(from, to)| at >= from && at < to);
        *visibility = if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

/// Moves models along their paths: positions lerped, turns slerped between
/// keys, held before the first and after the last.
fn follow_paths(
    time: Res<Time>,
    held: Res<AnimationTime>,
    mut models: Query<(&FollowPath, &mut Transform), Without<DormantCell>>,
) {
    let seconds = animation_seconds(&time, &held);
    for (path, mut transform) in &mut models {
        let at = within(seconds, path.period);
        let next = path.keys.partition_point(|key| key.0 <= at);
        let (position, rotation) = match (next.checked_sub(1), path.keys.get(next)) {
            (Some(i), Some(b)) => {
                let a = &path.keys[i];
                let f = if b.0 > a.0 {
                    (at - a.0) / (b.0 - a.0)
                } else {
                    0.0
                };
                (a.1.lerp(b.1, f), a.2.slerp(b.2, f))
            }
            (Some(i), None) => (path.keys[i].1, path.keys[i].2),
            (None, Some(b)) => (b.1, b.2),
            (None, None) => continue,
        };
        transform.translation = position;
        transform.rotation = rotation;
    }
}

/// Builds the material for one mesh of a mod-shipped lightsaber blade
/// (`BladeSpec::meshes`), kept unlit and unshadowed so directional lamp
/// shading and shadows never darken a 3D inner beam.
pub(crate) fn shipped_odyssey_material(
    image: Option<Handle<Image>>,
    part: &asset_odyssey::model::MeshIr,
    facts: &asset_odyssey::texture::TextureFacts,
    area: &kjk_game::lights::AreaLight,
) -> OdysseyMaterial {
    let mut blade_facts = facts.clone();
    // Shipped blade materials never bind an envmap, so a blade texture's
    // alpha is always coverage rather than an envmap mask (`OpaqueEnvMasked`).
    blade_facts.envmap = None;
    if blade_facts.adds_light() {
        blade_facts.blending = asset_odyssey::texture::Blending::Additive;
    }
    let raw_surface = kjk_game::surface::surface(
        (part.transparency_hint, false),
        part.alpha,
        (Some(&blade_facts), &[&blade_facts]),
    );
    // Crossed alpha-blended blade planes must not write depth or bypass
    // `legacy_blend` (unlike opaque character skin/foliage `OpaqueAlpha`).
    let surface = match raw_surface {
        Surface::OpaqueAlpha => Surface::Blend,
        other => other,
    };
    let has_alpha = (blade_facts.alpha && blade_facts.alpha_mean != Some(1.0)) || part.alpha < 1.0;
    let lighting = Lighting::shipped_blade(part, &blade_facts);
    OdysseyMaterial::new(Vec4::ONE, image, None, None, surface, &lighting, area)
        .opaque_texture(!blade_facts.alpha)
        .culled(!blade_facts.decal)
        .glowing(shipped_glow(surface, has_alpha))
        .unlit_unshadowed()
}

/// The material of one of a blade's own planes (`BladeSpec::planes`), which
/// the games draw from both sides. One that `covers` what is behind it is
/// blended by its alpha and drawn over the blade's other planes, which lie in
/// the same place. A cut-out one (`blending punchthrough`) is too, because
/// the solid surfaces are drawn before the ones that add light, and the
/// blade's halo would then brighten its dark core.
fn blade_plane_material(
    image: Option<Handle<Image>>,
    part: &asset_odyssey::model::MeshIr,
    (facts, covers): (&asset_odyssey::texture::TextureFacts, bool),
    area: &kjk_game::lights::AreaLight,
) -> OdysseyMaterial {
    let mut facts = facts.clone();
    if covers {
        facts.blending = asset_odyssey::texture::Blending::Default;
    }
    shipped_odyssey_material(image, part, &facts, area)
        .culled(false)
        .over(covers)
}

/// How many times as bright one mesh of a blade a mod ships is drawn under
/// Enhanced lighting (`BLADE_CORE_GLOW`). Solid meshes without translucent
/// alpha coverage (whether `Surface::Opaque` or a `decal 1` `Surface::Blend`
/// 3D core like the Schematic Lightsaber Mod) receive `BLADE_CORE_GLOW` so
/// bloom spreads a colour halo around them. Additive planes and feathered
/// translucent alpha planes (`has_alpha`) stay at `1.0` so they composite in
/// gamma space through `legacy_blend` without `HDR_GLOW` blowing out faint
/// outer alpha texels into white slabs.
pub(crate) fn shipped_glow(surface: Surface, has_alpha: bool) -> f32 {
    if !has_alpha && !matches!(surface, Surface::Additive | Surface::AddOne) {
        BLADE_CORE_GLOW
    } else {
        1.0
    }
}

/// A blade's trail at `at` (seconds) from its keys, one per client frame
/// it was drawn: every two keys in a row are a segment, a quad from the
/// newer key's edge back to the older one's, showing for the newer key's
/// life and fading out over it, its texture sliding along as it ages.
/// Coloured `color`; none when no segment shows.
fn trail_quads(keys: &[kjk_game::viewer::TrailKey], at: f32, color: [f32; 3]) -> Option<Quads> {
    trail_quads_of(keys, at, |age| [color[0], color[1], color[2], 1.0 - age])
}

/// The trail's untinted second stage over the same segments (JA's
/// `rgbGen identity`: white, with no fade of its own).
fn trail_core_quads(keys: &[kjk_game::viewer::TrailKey], at: f32) -> Option<Quads> {
    trail_quads_of(keys, at, |_| [1.0; 4])
}

/// The trail's quads and, when the blade draws one (`with_core`), those of
/// its core over the same segments.
fn trail_and_core(
    keys: &[kjk_game::viewer::TrailKey],
    at: f32,
    color: [f32; 3],
    with_core: bool,
) -> (Option<Quads>, Option<Quads>) {
    let core = with_core.then(|| trail_core_quads(keys, at)).flatten();
    (trail_quads(keys, at, color), core)
}

fn trail_quads_of(
    keys: &[kjk_game::viewer::TrailKey],
    at: f32,
    colour: impl Fn(f32) -> [f32; 4],
) -> Option<Quads> {
    let game = game_to_bevy();
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut colours = Vec::new();
    for pair in keys.windows(2) {
        let (old, new) = (&pair[0], &pair[1]);
        let life = new.life_ms / 1000.0;
        // Skipped when it has no life, is not made yet or is gone (a NaN
        // anywhere skips nothing).
        if life <= 0.0 || at < new.time || at >= new.time + life {
            continue;
        }
        let age = (at - new.time) / life;
        // How far back the older edge's texture starts: one less what is
        // left of that edge's alpha.
        let back = 1.0 - (1.0 - (new.time - old.time) / life);
        let colour = colour(age);
        let corners = [
            (new.base, [age, 1.0]),
            (new.tip, [age, 0.0]),
            (old.tip, [back + age, 0.0]),
            (old.base, [back + age, 1.0]),
        ];
        for (point, uv) in corners {
            positions.push((game * Vec3::from_array(point)).to_array());
            uvs.push(uv);
            colours.push(colour);
        }
    }
    (!positions.is_empty()).then_some(Quads {
        positions,
        uvs,
        colours: Some(colours),
    })
}

/// A repeatable stand-in for the game's per-frame random number in
/// [-1, 1], from the animation time and a counter, so held shots repeat.
fn flicker(seconds: f32, salt: u32) -> f32 {
    let x = kjk_game::view_rng::mix32_salted((seconds * 1000.0) as u32, salt);
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Draws every saber blade this frame as JA's client draws one: a live
/// blade grows and shrinks with its ignition and leaves a trail key each
/// frame, a recorded one follows its clip's length and shown ranges. A lit
/// blade is two tubes from the hilt to the tip, a core and a glow
/// (`saber_capsule`). With `KJK_SABER_BLADE=sprites`, or when its textures
/// are missing, it is JA's row of camera-facing glow sprites from the tip
/// back to the hilt, each a little larger than the last, a larger sprite at
/// the hilt, and a core quad from the tip to a unit behind the hilt turned to
/// face the eye. The radii jitter a little each frame, and a blade still
/// growing or shrinking is drawn thicker. A blade its mod ships is its own
/// meshes instead, stretched along the blade to its length now. Fills
/// `DrawnBlades` and the `blade_ends` dump fact. Nothing happens without
/// exactly one scene camera.
#[allow(clippy::too_many_arguments)]
fn draw_blades(
    (time, held, render_origin): (Res<Time>, Res<AnimationTime>, Option<Res<RenderOrigin>>),
    mut blades: Query<&mut Blade, Without<DormantCell>>,
    lives: Res<LiveBlades>,
    mut drawn: ResMut<DrawnBlades>,
    transforms: Query<&GlobalTransform, Without<kjk_game::passes::DynamicLegacyBounds>>,
    cameras: Query<(&GlobalTransform, Has<kjk_game::passes::LinearLegacyBlend>), With<FlyCamera>>,
    mut stores: crate::quad_list::SprayStores,
    mut part_vis: Query<
        (
            &mut Visibility,
            &mut Transform,
            &mut GlobalTransform,
            &mut bevy::camera::primitives::Aabb,
            &mut kjk_game::passes::DynamicLegacyBounds,
        ),
        Without<FlyCamera>,
    >,
    (mut lights, mut facts): (ResMut<BladeLights>, ResMut<DumpFacts>),
    mut capsules: ResMut<Assets<crate::saber_capsule::CapsuleMaterial>>,
) {
    let Ok((camera, linear_main)) = cameras.single() else {
        return;
    };
    let dump = facts.wanted();
    if blades.is_empty() && drawn.0.is_empty() && lives.0.is_empty() && lights.0.is_empty() && !dump
    {
        return;
    }
    let mut lit = Vec::new();
    drawn.0.clear();
    drawn.0.resize(lives.0.len(), None);
    let seconds = animation_seconds(&time, &held);
    let eye = camera.translation();
    let right = camera.right().as_vec3();
    let up = camera.up().as_vec3();
    let to_game = game_to_bevy().inverse();
    let unit = asset_ja::UNIT;
    let rounded = |v: Vec3| {
        (to_game * v)
            .to_array()
            .map(|x| (x * 1000.0).round() / 1000.0)
    };
    let mut ends = Vec::new();

    for (place, mut blade) in blades.iter_mut().enumerate() {
        let salt = place as u32 * 16;
        let Ok(hilt) = transforms.get(blade.hilt) else {
            continue;
        };
        let blade = &mut *blade;
        let origin = hilt.transform_point(blade.origin);
        let dir = hilt
            .affine()
            .transform_vector3(blade.dir)
            .normalize_or_zero();
        let at = within(seconds, blade.period);

        // How long it is now (units), and its trail, if it draws one.
        let (current, trail) = match &mut blade.live {
            Some(live) => {
                let wanted = lives.get(blade.spec);
                let current = if blade.trail_only {
                    0.0
                } else {
                    live.length(wanted.lit, seconds, blade.length)
                };
                let tip_len = if blade.trail_only {
                    blade.length
                } else {
                    current + 3.0
                };
                let life_ms = if blade.trail_only || current >= 0.5 {
                    wanted.trail_ms
                } else {
                    0.0
                };
                live.trail(kjk_game::viewer::TrailKey {
                    time: seconds,
                    base: (to_game * origin).to_array(),
                    // Three units past the blade's tip (or tip of a slash blade).
                    tip: (to_game * (origin + dir * tip_len * unit)).to_array(),
                    life_ms,
                });
                let keys = live.recent.make_contiguous();
                let trail =
                    trail_and_core(keys, seconds, blade.trail_color, blade.trail_core.is_some());
                (current, Some(trail))
            }
            None => {
                let hidden = !blade.shown.is_empty()
                    && !blade.shown.iter().any(|&(from, to)| from <= at && at < to);
                let length = if hidden {
                    0.0
                } else {
                    asset_odyssey::anim::sample_position(&blade.extend, at)
                        .map_or(blade.length, |extent| extent[0])
                };
                let trail = (!blade.trail.is_empty()).then(|| {
                    trail_and_core(
                        &blade.trail,
                        at,
                        blade.trail_color,
                        blade.trail_core.is_some(),
                    )
                });
                (length, trail)
            }
        };
        if let Some((trail, core)) = trail {
            let empty = trail.is_none();
            if !(empty && blade.trail_empty) {
                let mut trail = trail.unwrap_or(Quads::EMPTY);
                let mut core = core.unwrap_or(Quads::EMPTY);
                let (trail_mid, trail_bounds) = if empty {
                    (Vec3::ZERO, kjk_game::passes::DynamicLegacyBounds::Empty)
                } else if let Some(aabb) = kjk_game::passes::aabb_from_positions(&trail.positions) {
                    let mid = Vec3::from(aabb.center);
                    for p in &mut trail.positions {
                        *p = (Vec3::from_array(*p) - mid).to_array();
                    }
                    for p in &mut core.positions {
                        *p = (Vec3::from_array(*p) - mid).to_array();
                    }
                    (
                        mid,
                        kjk_game::passes::DynamicLegacyBounds::Box(
                            bevy::camera::primitives::Aabb {
                                center: Vec3::ZERO.into(),
                                half_extents: aabb.half_extents,
                            },
                        ),
                    )
                } else {
                    (Vec3::ZERO, kjk_game::passes::DynamicLegacyBounds::Unbounded)
                };
                let trail_vis = if empty {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                };
                let trail_xf = Transform::from_translation(trail_mid);
                let trail_gxf = GlobalTransform::from_translation(trail_mid);
                let trail_aabb = match trail_bounds {
                    kjk_game::passes::DynamicLegacyBounds::Box(aabb) => aabb,
                    _ => Default::default(),
                };
                for &entity in &blade.trail_entities {
                    if let Ok((mut vis, mut xf, mut gxf, mut aabb, mut bounds)) =
                        part_vis.get_mut(entity)
                    {
                        vis.set_if_neq(trail_vis);
                        xf.set_if_neq(trail_xf);
                        gxf.set_if_neq(trail_gxf);
                        aabb.set_if_neq(trail_aabb);
                        bounds.set_if_neq(trail_bounds);
                    }
                }
                blade.trail_quads.write(&trail, stores.assets());
                if let Some(list) = &mut blade.trail_core {
                    list.write(&core, stores.assets());
                }
            }
            blade.trail_empty = empty;
        }

        if blade.trail_only || current < 0.5 {
            if !blade.glow_empty {
                for list in [&mut blade.glow, &mut blade.core] {
                    list.write(&Quads::EMPTY, stores.assets());
                }
                let (meshes, ..) = stores.assets();
                for part in &blade.shipped {
                    if let Some(mut asset) = meshes.get_mut(&part.mesh) {
                        *asset = blade_mesh(Vec::new(), Vec::new());
                    }
                }
                let tubes = blade.capsule.iter().map(|part| part.entity);
                for entity in blade.glow_entities.iter().copied().chain(tubes) {
                    if let Ok((mut vis, mut xf, mut gxf, mut aabb, mut bounds)) =
                        part_vis.get_mut(entity)
                    {
                        vis.set_if_neq(Visibility::Hidden);
                        xf.set_if_neq(Transform::IDENTITY);
                        gxf.set_if_neq(GlobalTransform::IDENTITY);
                        aabb.set_if_neq(Default::default());
                        bounds.set_if_neq(kjk_game::passes::DynamicLegacyBounds::Empty);
                    }
                }
                blade.glow_empty = true;
            }
            continue;
        }
        blade.glow_empty = false;
        let length = current * unit;
        let start = origin + dir * length;
        let mid = (origin + start) * 0.5;
        let pad = Vec3::splat((blade.radius.max(6.0) * 1.5) * unit);
        let blade_bounds = kjk_game::passes::DynamicLegacyBounds::Box(
            bevy::camera::primitives::Aabb::from_min_max(
                (origin.min(start) - pad) - mid,
                (origin.max(start) + pad) - mid,
            ),
        );
        let blade_aabb = match blade_bounds {
            kjk_game::passes::DynamicLegacyBounds::Box(aabb) => aabb,
            _ => Default::default(),
        };
        let blade_xf = Transform::from_translation(mid);
        let blade_gxf = GlobalTransform::from_translation(mid);
        for &entity in &blade.glow_entities {
            if let Ok((mut vis, mut xf, mut gxf, mut aabb, mut bounds)) = part_vis.get_mut(entity) {
                vis.set_if_neq(Visibility::Inherited);
                xf.set_if_neq(blade_xf);
                gxf.set_if_neq(blade_gxf);
                aabb.set_if_neq(blade_aabb);
                bounds.set_if_neq(blade_bounds);
            }
        }
        lit.extend(blade_lights(origin, dir * length, blade.trail_color));
        if dump {
            ends.push(serde_json::json!({ "hilt": rounded(origin), "tip": rounded(start) }));
        }
        if blade.live.is_some()
            && let Some(slot) = drawn.0.get_mut(blade.spec)
        {
            // In the level, wherever the render origin is now.
            *slot = Some([origin, start].map(|at| to_game_world(at, render_origin.as_deref())));
        }
        // A blade its mod ships: its own meshes, stretched to the length.
        if !blade.shipped.is_empty() {
            let stretch = if blade.reach > 0.0 {
                length / blade.reach
            } else {
                1.0
            };
            let (meshes, ..) = stores.assets();
            for part in &blade.shipped {
                if let Some(mut asset) = meshes.get_mut(&part.mesh) {
                    part.write_mesh(&mut asset, hilt, (blade.origin, blade.dir), stretch, mid);
                }
            }
            continue;
        }
        // Growing or shrinking, it is drawn thicker.
        let fatter = if current < blade.length {
            1.0 + 2.0 / current
        } else {
            1.0
        };
        // The radii jitter by up to 7.5 %.
        let range = blade.radius * 0.075;

        // The tubes, with JA's sprite and core sizes jittering as they do
        // below.
        if !blade.capsule.is_empty() {
            use crate::saber_capsule::Part;
            let r = (blade.radius - range + flicker(seconds, salt) * range) * fatter * unit;
            let w = (blade.radius / 3.0 + flicker(seconds, salt + 2) * range) * fatter * unit;
            let enhanced = kjk_game::rolloff::enhanced_in_shaders();
            for tube in &blade.capsule {
                let (radius, glow) = match tube.part {
                    Part::Core => (w, BLADE_CORE_GLOW),
                    Part::Glow => (r, BLADE_GLOW),
                };
                let brightness = if enhanced { glow } else { 1.0 };
                let linear = u32::from(linear_main && tube.part == Part::Core);
                let placed = crate::saber_capsule::placed(origin, start, radius);
                if let Ok((mut vis, mut xf, mut gxf, mut aabb, mut bounds)) =
                    part_vis.get_mut(tube.entity)
                {
                    vis.set_if_neq(Visibility::Inherited);
                    xf.set_if_neq(placed);
                    gxf.set_if_neq(GlobalTransform::from(placed));
                    aabb.set_if_neq(UNIT_BOX);
                    bounds.set_if_neq(kjk_game::passes::DynamicLegacyBounds::Box(UNIT_BOX));
                }
                if capsules.get(&tube.material).is_some_and(|made| {
                    made.capsule.brightness != brightness || made.capsule.linear != linear
                }) && let Some(mut made) = capsules.get_mut(&tube.material)
                {
                    made.capsule.brightness = brightness;
                    made.capsule.linear = linear;
                }
            }
            continue;
        }

        // The glow: sprites from the tip back to the hilt, then one at it.
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        let mut sprite = |centre: Vec3, r: f32| {
            let corners = [
                (-right - up, [0.0, 1.0]),
                (right - up, [1.0, 1.0]),
                (right + up, [1.0, 0.0]),
                (-right + up, [0.0, 0.0]),
            ];
            for (corner, uv) in corners {
                positions.push(((centre - mid) + corner * r).to_array());
                uvs.push(uv);
            }
        };
        let mut along = length;
        let mut r = (blade.radius - range + flicker(seconds, salt) * range) * fatter * unit;
        while along > 0.0 {
            sprite(origin + dir * along, r);
            along -= r * 0.65;
            r += 0.017 * unit;
        }
        sprite(
            origin,
            (5.5 + (flicker(seconds, salt + 1) * 0.5 + 0.5) * 0.25) * unit,
        );
        let glow = Quads {
            positions,
            uvs,
            colours: None,
        };
        blade.glow.write(&glow, stores.assets());

        let end = origin - dir * unit;

        // The core: one quad along the blade, turned to face the eye.
        let side = (start - eye).cross(end - eye).normalize_or_zero();
        let w = (blade.radius / 3.0 + flicker(seconds, salt + 2) * range) * fatter * unit;
        let core = vec![
            ((start - mid) + side * w).to_array(),
            ((start - mid) - side * w).to_array(),
            ((end - mid) - side * w).to_array(),
            ((end - mid) + side * w).to_array(),
        ];
        let core_uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let core = Quads {
            positions: core,
            uvs: core_uvs,
            colours: None,
        };
        blade.core.write(&core, stores.assets());
    }
    if dump {
        facts
            .0
            .insert("blade_ends".into(), serde_json::Value::Array(ends));
    }
    lights.set_if_neq(BladeLights(lit));
}

/// A lit blade's segment light from `origin` along `blade` (Bevy space), in
/// its `colour` eased toward white. Using one segment light in place of two
/// point lights halves combat shadow ray work per lightsaber while matching
/// brightness and giving line-shaped specular streaks.
fn blade_lights(origin: Vec3, blade: Vec3, colour: [f32; 3]) -> impl Iterator<Item = GpuLight> {
    let colour = Vec3::from_array(colour).lerp(Vec3::ONE, BLADE_LIGHT_WHITE);
    let len = blade.length();
    let dir = if len > 1e-4 { blade / len } else { Vec3::Y };
    std::iter::once(GpuLight {
        position_radius: (origin + blade * BLADE_LIGHT_CENTRE).extend(BLADE_LIGHT_RADIUS),
        color_multiplier: colour.extend(BLADE_LIGHT_STRENGTH),
        kind: kjk_game::lights::fight_kind(false),
        way: dir.extend(len * BLADE_LIGHT_HALF),
        ..Default::default()
    })
}

/// Spawns a synthetic `backgroundgeometry` (`background: true`) MDL through
/// `ModelIr::from_model` and `Spawner::model` and verifies that room meshes
/// write depth, stay opaque, keep shadow reception, and join `RayRoom`, and
/// that non-room opaque meshes remain shadow casters.
#[cfg(feature = "probes")]
pub(crate) fn background_geometry_probe() -> Result<String, String> {
    use std::collections::BTreeMap;

    use asset_odyssey::model::ModelIr;
    use asset_odyssey::texture::TextureIr;
    use bevy::ecs::system::SystemState;
    use fmt_odyssey::mdl::{Face, Mesh as MdlMesh, Model, Node};
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let mesh = MdlMesh {
        bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        textures: ["dan_grass07".into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: true,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv2: Vec::new(),
        faces: vec![Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [0xffff; 3],
            vertices: [0, 1, 2],
        }],
        indices: Vec::new(),
        skin: None,
        dangly: None,
        aabb: None,
        saber: false,
    };
    let model = Model {
        name: "601danb".into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: true,
        supermodel: None,
        bounding_box: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        radius: 1.0,
        animation_scale: 1.0,
        root: Node {
            flags: 0x0021,
            number: 0,
            name: "hillgtop".into(),
            position: [0.0; 3],
            orientation: [0.0, 0.0, 0.0, 1.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: Some(mesh),
            children: Vec::new(),
            animated: false,
        },
        animations: Vec::new(),
    };
    let ir = ModelIr::from_model(&model);
    let mut textures = BTreeMap::new();
    let tex = TextureIr::from_texture(
        &Texture {
            format: PixelFormat::Rgb8,
            layers: vec![vec![Mip {
                width: 4,
                height: 4,
                data: vec![128; 48],
            }]],
            cube: false,
            txi: Txi::default(),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: true,
            header_key: None,
        },
        None,
    )
    .ok_or_else(|| "failed to build test TextureIr".to_string())?;
    textures.insert("dan_grass07".to_string(), tex);

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<Image>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<ShaderBuffer>>();
    world.init_resource::<kjk_game::dangly::SwaySlots>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();
    world.init_resource::<crate::saber_capsule::Looks>();

    let parent = world.spawn_empty().id();
    let area = AreaLight {
        shadowed: true,
        ..AreaLight::ambient([0.5; 3])
    };
    let mut room_placed = Placed::at(ir.clone(), [0.0; 3]);
    room_placed.is_static = true;
    let obj_placed = Placed::at(ir, [0.0; 3]);

    let mut state: SystemState<(Commands, ModelAssets)> = SystemState::new(&mut world);
    {
        let (mut commands, mut assets) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        let (images, mut stores) = assets.split();
        let mut spawner = Spawner::new(&textures, area, images);
        spawner.room = Some(0);
        spawner.walled = true;
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&room_placed, 0, true),
            (parent, Transform::IDENTITY),
        );
    }
    state.apply(&mut world);

    let mut q = world.query::<(
        Entity,
        &MeshMaterial3d<OdysseyMaterial>,
        Option<&crate::ray_structures::RayRoom>,
    )>();
    let spawned_meshes: Vec<_> = q
        .iter(&world)
        .map(|(e, mat, rr)| (e, mat.0.clone(), rr.map(|r| r.0)))
        .collect();
    if spawned_meshes.len() != 1 {
        return Err(format!(
            "expected 1 spawned room mesh, got {}",
            spawned_meshes.len()
        ));
    }
    let (_, handle, ray_room) = &spawned_meshes[0];
    let mat = world
        .resource::<Assets<OdysseyMaterial>>()
        .get(handle)
        .ok_or_else(|| "missing OdysseyMaterial asset".to_string())?;
    let key = crate::material::OdysseyKey::from(mat);
    let room_ok = matches!(mat.alpha_mode(), AlphaMode::Opaque)
        && key.writes_depth()
        && mat.has_shadowed_and_opaque_flags()
        && *ray_room == Some(0);
    let room_diag = format!(
        "alpha_mode={:?} depth_write={} flags_ok={} ray_room={ray_room:?}",
        mat.alpha_mode(),
        key.writes_depth(),
        mat.has_shadowed_and_opaque_flags(),
    );

    let obj_solid = {
        let (mut commands, mut assets) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        let (images, mut stores) = assets.split();
        let mut spawner = Spawner::new(&textures, area, images);
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&obj_placed, 1, false),
            (parent, Transform::IDENTITY),
        );
        spawner.solid
    };
    state.apply(&mut world);

    sim::probe::check(
        room_ok && obj_solid,
        format!("{room_diag} obj_solid={obj_solid}"),
    )
}

/// Visual regression probes for scene spawning (#1010 multi-hop headgear owner
/// tag resolution and dc1578531/gh998 centered blade bounds & opaque-only glow).
#[cfg(feature = "probes")]
pub fn visual_probes() -> sim::probe::Checks {
    vec![
        (
            "two-hop hooked headgear resolves root body owner_tag",
            headgear_owner_tag_probe(),
        ),
        (
            "blade glow centers local vertices and gates shipped glow to opaque core",
            blade_centering_and_glow_probe(),
        ),
        (
            "shipped 3D blade core is unlit and unshadowed",
            shipped_blade_unlit_unshadowed_probe(),
        ),
        (
            "a drawn blade's place in the level does not move with the render origin",
            drawn_blade_origin_probe(),
        ),
        (
            "empty creature weapon model falls back to variation 001",
            creature_weapon_fallback_probe(),
        ),
        (
            "dead baked klm with isolated hot outlier falls back to stored fill",
            dead_klm_fallback_probe(),
        ),
        (
            "binary cutout promotion respects classic, weapons, worn parts, and fading whole guards",
            binary_cutout_promotion_guards_probe(),
        ),
        (
            "live mode swap restores classic OpaqueAlpha material and automatic MotionProxy",
            mode_swap_restores_classic_cutout_probe(),
        ),
        (
            "static room merge keeps every triangle in place and RayRoom",
            room_merge_probe(),
        ),
        (
            "animated nodes and see-through surfaces stay unmerged",
            dynamic_and_transparent_unmerged_probe(),
        ),
        (
            "pruned room hangs a see-through part at its node's place",
            pruned_room_see_through_probe(),
        ),
        (
            "a placeable node a stunt clip names stays unmerged",
            stunt_node_unmerged_probe(),
        ),
        (
            "mesh cache shares one mesh among identical placeables",
            mesh_cache_dedup_probe(),
        ),
        (
            "ray records made in slices on several threads equal those made whole",
            ray_tris_slices_probe(),
        ),
        (
            "mesh data hashed in pieces gives one key to equal meshes and another to a mesh with one vertex moved",
            mesh_key_pieces_probe(),
        ),
    ]
}

#[cfg(feature = "probes")]
pub fn alpha_mip_probes() -> sim::probe::Checks {
    vec![
        ("mip0_untouched", mip0_untouched_probe()),
        ("bc3_in_place_mode_safety", bc3_in_place_mode_safety_probe()),
        (
            "thin_fence_distant_coverage",
            thin_fence_distant_coverage_probe(),
        ),
        (
            "shared_images_variant_isolation",
            shared_images_variant_isolation_probe(),
        ),
        (
            "flipbook_cutout_rescaled_all_frames",
            flipbook_cutout_rescaled_all_frames_probe(),
        ),
    ]
}

#[cfg(feature = "probes")]
fn headgear_owner_tag_probe() -> Result<String, String> {
    use std::collections::BTreeMap;

    use asset_odyssey::model::ModelIr;
    use asset_odyssey::texture::TextureIr;
    use bevy::ecs::system::SystemState;
    use fmt_odyssey::mdl::{Face, Mesh as MdlMesh, Model, Node};
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let make_model = |name: &str| {
        let mesh = MdlMesh {
            bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
            textures: ["dan_grass07".into(), "".into(), "".into(), "".into()],
            diffuse: [1.0; 3],
            ambient: [1.0; 3],
            transparency_hint: 0,
            render: true,
            shadow: false,
            lightmapped: false,
            background: false,
            beaming: false,
            rotate_texture: false,
            animate_uv: None,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            uv2: Vec::new(),
            faces: vec![Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [0xffff; 3],
                vertices: [0, 1, 2],
            }],
            indices: Vec::new(),
            skin: None,
            dangly: None,
            aabb: None,
            saber: false,
        };
        ModelIr::from_model(&Model {
            name: name.into(),
            classification: 0,
            subclassification: 0,
            affected_by_fog: true,
            supermodel: None,
            bounding_box: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
            radius: 1.0,
            animation_scale: 1.0,
            root: Node {
                flags: 0x0021,
                number: 0,
                name: format!("{name}_root"),
                position: [0.0; 3],
                orientation: [0.0, 0.0, 0.0, 1.0],
                controllers: Vec::new(),
                light: None,
                reference: None,
                emitter: None,
                mesh: Some(mesh),
                children: Vec::new(),
                animated: false,
            },
            animations: Vec::new(),
        })
    };

    let mut textures = BTreeMap::new();
    let tex = TextureIr::from_texture(
        &Texture {
            format: PixelFormat::Rgb8,
            layers: vec![vec![Mip {
                width: 4,
                height: 4,
                data: vec![128; 48],
            }]],
            cube: false,
            txi: Txi::default(),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: true,
            header_key: None,
        },
        None,
    )
    .ok_or_else(|| "failed to build test TextureIr".to_string())?;
    textures.insert("dan_grass07".to_string(), tex);

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<Image>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<ShaderBuffer>>();
    world.init_resource::<kjk_game::dangly::SwaySlots>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();
    world.init_resource::<crate::saber_capsule::Looks>();

    let parent = world.spawn_empty().id();
    let area = AreaLight::ambient([0.5; 3]);
    let body = Placed::at(make_model("body"), [0.0; 3]);
    let mut head = Placed::at(make_model("head"), [0.0; 3]);
    head.hook = Some((0, 0));
    let mut headgear = Placed::at(make_model("i_mask_010"), [0.0; 3]);
    headgear.hook = Some((1, 0));

    let mut state: SystemState<(Commands, ModelAssets)> = SystemState::new(&mut world);
    {
        let (mut commands, mut assets) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        let (images, mut stores) = assets.split();
        let mut spawner = Spawner::new(&textures, area, images);
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&body, 0, false),
            (parent, Transform::IDENTITY),
        );
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&head, 1, false),
            (parent, Transform::IDENTITY),
        );
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&headgear, 2, false),
            (parent, Transform::IDENTITY),
        );
    }
    state.apply(&mut world);

    let mut q = world.query::<&bevy::mesh::MeshTag>();
    let expected = owner_tag(0).value;
    let tags: Vec<u32> = q.iter(&world).map(|tag| tag.value).collect();
    let all_root = tags.len() == 3 && tags.iter().all(|&tag| tag == expected);
    sim::probe::check(all_root, format!("expected=0x{expected:x} tags={tags:?}"))
}

/// A made-up blade core a mod ships: no self-illumination, fully opaque,
/// lit by ambient and diffuse light of 1.
#[cfg(feature = "probes")]
fn probe_blade_core() -> asset_odyssey::model::MeshIr {
    asset_odyssey::model::MeshIr {
        node: 0,
        positions: vec![],
        normals: vec![],
        uv1: vec![],
        uv2: vec![],
        indices: vec![],
        texture: Some("w_lsabcr_probe".to_string()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

/// A 3D blade core a mod ships is drawn unlit and unshadowed, whether its
/// texture is solid or a blended decal (`shipped_odyssey_material`).
#[cfg(feature = "probes")]
fn shipped_blade_unlit_unshadowed_probe() -> Result<String, String> {
    let part = probe_blade_core();
    let area = kjk_game::lights::AreaLight {
        shadowed: true,
        probed: true,
        ..kjk_game::lights::AreaLight::ambient([0.2; 3])
    };
    let opaque = shipped_odyssey_material(None, &part, &TextureFacts::default(), &area);
    let blended = shipped_odyssey_material(
        None,
        &part,
        &TextureFacts {
            decal: true,
            alpha: true,
            ..Default::default()
        },
        &area,
    );
    sim::probe::check(
        opaque.is_unlit_unshadowed() && blended.is_unlit_unshadowed(),
        format!(
            "opaque {}, blended {}",
            opaque.is_unlit_unshadowed(),
            blended.is_unlit_unshadowed()
        ),
    )
}

/// One lit blade drawn with the render origin at the level's and with it moved
/// off, as in a world of several levels: `DrawnBlades` has it at its place in
/// the level both times.
#[cfg(feature = "probes")]
fn drawn_blade_origin_probe() -> Result<String, String> {
    use bevy::ecs::system::{RunSystemOnce, SystemState};

    let hilt_at = Vec3::new(40.0, -12.0, 1.0);
    let drawn = |origin_mm: [i64; 3]| -> Result<[Vec3; 2], String> {
        let origin = RenderOrigin {
            origin_mm,
            ..default()
        };
        let mut world = World::new();
        world.init_resource::<Time>();
        world.init_resource::<AnimationTime>();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<ShaderBuffer>>();
        world.init_resource::<Assets<OdysseyMaterial>>();
        world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();
        world.init_resource::<BladeLights>();
        world.init_resource::<DumpFacts>();
        world.init_resource::<DrawnBlades>();
        world.insert_resource(origin);
        world.insert_resource(LiveBlades(vec![LiveBlade {
            lit: true,
            trail_ms: 0.0,
        }]));
        world.spawn((GlobalTransform::IDENTITY, FlyCamera::default()));
        let at = kjk_game::scene::to_bevy_world(hilt_at, Some(&origin));
        let hilt = world.spawn(GlobalTransform::from_translation(at)).id();
        let mut state: SystemState<crate::quad_list::SprayStores> = SystemState::new(&mut world);
        let mut quads = {
            let mut stores = (state.get_mut(&mut world)).map_err(|error| format!("{error:?}"))?;
            [(); 3].map(|()| {
                let area = kjk_game::lights::AreaLight::ambient([0.2; 3]);
                let facts = TextureFacts::default();
                let look = shipped_odyssey_material(None, &probe_blade_core(), &facts, &area);
                let (meshes, buffers, materials) = stores.assets();
                Some(QuadList::new(look, false, (meshes, buffers, materials)))
            })
        };
        let mut quads = || {
            quads
                .iter_mut()
                .find_map(Option::take)
                .expect("three are made")
        };
        world.spawn(Blade {
            spec: 0,
            live: Some(Live::default()),
            trail_only: false,
            hilt,
            origin: Vec3::ZERO,
            dir: Vec3::Y,
            length: 40.0,
            radius: 3.0,
            glow: quads(),
            core: quads(),
            extend: Vec::new(),
            period: 0.0,
            trail: Vec::new(),
            trail_quads: quads(),
            trail_core: None,
            trail_color: [1.0; 3],
            shown: Vec::new(),
            glow_empty: true,
            trail_empty: true,
            glow_entities: Vec::new(),
            trail_entities: Vec::new(),
            shipped: Vec::new(),
            reach: 0.0,
            capsule: Vec::new(),
        });
        (world.run_system_once(draw_blades)).map_err(|error| format!("{error:?}"))?;
        let drawn = world.resource::<DrawnBlades>().0.first().copied();
        drawn.flatten().ok_or("no blade was drawn".to_string())
    };
    let (here, moved) = (drawn([0; 3])?, drawn([144_000, -72_000, 24_000])?);
    let off = |ends: [Vec3; 2]| ends[0].distance(hilt_at);
    sim::probe::check(
        off(here) < 1e-3 && off(moved) < 1e-3 && here[1].distance(moved[1]) < 1e-3,
        format!(
            "the hilt is off by {} m, and by {} m",
            off(here),
            off(moved)
        ),
    )
}

/// The planes of a mod's blade with a black core (`blade_plane_material`).
/// The halo adds light. The core is blended over it, whether its TXI says
/// `blending punchthrough`, `decal 1` or nothing. Both are drawn from both
/// sides, unlit, and no brighter than their textures.
#[cfg(feature = "probes")]
pub fn blade_plane_probes() -> sim::probe::Checks {
    use asset_odyssey::texture::Blending;
    let part = probe_blade_core();
    let area = kjk_game::lights::AreaLight::ambient([0.2; 3]);
    let halo = (Blending::Additive, true);
    let cores = [
        (Blending::PunchThrough, false),
        (Blending::Default, true),
        (Blending::Default, false),
    ];
    let mut wrong = Vec::new();
    let mut bias = |(blending, decal), covers| {
        let facts = TextureFacts {
            blending,
            decal,
            alpha: true,
            ..Default::default()
        };
        let made = blade_plane_material(None, &part, (&facts, covers), &area);
        let surface = if covers {
            Surface::Blend
        } else {
            Surface::Additive
        };
        if made.surface != surface
            || made.culled
            || made.params.glow.x != 1.0
            || !made.is_unlit_unshadowed()
        {
            wrong.push(format!(
                "{blending:?}, decal {decal}: {:?}, culled {}, glow {}",
                made.surface, made.culled, made.params.glow.x
            ));
        }
        Material::depth_bias(&made)
    };
    let halo = bias(halo, false);
    let over = cores.map(|core| bias(core, true));
    vec![(
        "a dark core is drawn over its halo",
        sim::probe::check(
            wrong.is_empty() && over.iter().all(|&core| core > halo),
            format!("wrong {wrong:?}, the halo sorts at {halo}, the cores at {over:?}"),
        ),
    )]
}

#[cfg(feature = "probes")]
fn blade_centering_and_glow_probe() -> Result<String, String> {
    let hilt = GlobalTransform::from_translation(Vec3::new(100.0, 25.0, -40.0));
    let center = Vec3::new(100.0, 25.5, -40.0);
    let shipped = Shipped {
        mesh: Handle::default(),
        positions: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
        normals: vec![Vec3::Z, Vec3::Z],
        uvs: vec![[0.0, 0.0], [1.0, 1.0]],
        indices: vec![],
    };
    let mut mesh = shipped.mesh(&hilt, (Vec3::ZERO, Vec3::Y), 1.0, center);
    shipped.write_mesh(&mut mesh, &hilt, (Vec3::ZERO, Vec3::Y), 1.0, center);
    let positions = mesh
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(|attr| attr.as_float3())
        .ok_or_else(|| "missing position attribute".to_string())?;
    let centered_ok = (Vec3::from_array(positions[0]) - Vec3::new(0.0, -0.5, 0.0)).length() < 1e-4
        && (Vec3::from_array(positions[1]) - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-4;
    let opaque_glow = shipped_glow(Surface::Opaque, false);
    let additive_glow = shipped_glow(Surface::Additive, true);
    let part = probe_blade_core();
    let area = kjk_game::lights::AreaLight::ambient([0.2; 3]);
    let cases = [
        (
            "solid_opaque_core",
            TextureFacts::default(),
            Surface::Opaque,
            BLADE_CORE_GLOW,
        ),
        (
            "solid_decal_core",
            TextureFacts {
                decal: true,
                alpha: false,
                ..Default::default()
            },
            Surface::Blend,
            BLADE_CORE_GLOW,
        ),
        (
            "feathered_decal_plane",
            TextureFacts {
                decal: true,
                alpha: true,
                ..Default::default()
            },
            Surface::Blend,
            1.0,
        ),
        (
            "feathered_non_decal_plane",
            TextureFacts {
                decal: false,
                alpha: true,
                ..Default::default()
            },
            Surface::Blend,
            1.0,
        ),
        (
            "feathered_envmap_plane",
            TextureFacts {
                decal: false,
                alpha: true,
                envmap: Some("cm_baremetal".to_string()),
                ..Default::default()
            },
            Surface::Blend,
            1.0,
        ),
        (
            "case_variant_additive_plane",
            TextureFacts {
                odd_blending: Some("Additive".to_string()),
                alpha: true,
                ..Default::default()
            },
            Surface::Additive,
            1.0,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, facts, wanted_surface, wanted_glow) in &cases {
        let mat = shipped_odyssey_material(None, &part, facts, &area);
        if mat.surface != *wanted_surface || (mat.params.glow.x - *wanted_glow).abs() >= 1e-5 {
            wrong.push(format!(
                "{name}: got ({:?}, {}), wanted ({:?}, {})",
                mat.surface, mat.params.glow.x, wanted_surface, wanted_glow
            ));
        }
    }
    let glow_ok = (opaque_glow - BLADE_CORE_GLOW).abs() < 1e-5
        && (additive_glow - 1.0).abs() < 1e-5
        && wrong.is_empty();
    sim::probe::check(
        centered_ok && glow_ok,
        format!("pos={positions:?} opaque={opaque_glow} additive={additive_glow} wrong={wrong:?}"),
    )
}

#[cfg(feature = "probes")]
fn creature_weapon_fallback_probe() -> Result<String, String> {
    use std::collections::BTreeMap;

    let name_ok = kjk_game::viewer::weapon_fallback_name("w_hvyblstr_006").as_deref()
        == Some("w_hvyblstr_001")
        && kjk_game::viewer::weapon_fallback_name("w_hvyblstr_001").is_none()
        && kjk_game::viewer::weapon_fallback_name("g_w_null").is_none();
    let k1_status = match kjk_game::k1_resolver() {
        Some(resolver) => {
            let mut cache = BTreeMap::new();
            let loaded =
                kjk_game::viewer::load_weapon_model(&mut cache, &resolver, "w_hvyblstr_006")?;
            let ok = loaded.as_ref().is_some_and(|ir| !ir.meshes.is_empty());
            if !ok {
                return Err(format!(
                    "K1 w_hvyblstr_006 fallback resolved={:?}",
                    loaded.map(|ir| (ir.name, ir.meshes.len()))
                ));
            }
            format!("k1_resolved={}", loaded.unwrap().name)
        }
        None => "no_k1_install".to_string(),
    };
    sim::probe::check(name_ok, k1_status)
}

#[cfg(feature = "probes")]
fn dead_klm_fallback_probe() -> Result<String, String> {
    use asset_odyssey::lightmap::pack_texel;
    use asset_odyssey::texture::{Encoding, TextureIr};
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let stored = TextureIr::from_texture(
        &Texture {
            format: PixelFormat::Rgb8,
            layers: vec![vec![Mip {
                width: 8,
                height: 8,
                data: vec![48; 8 * 8 * 3],
            }]],
            cube: false,
            txi: Txi::default(),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: true,
            header_key: None,
        },
        None,
    )
    .ok_or_else(|| "failed to build stored TextureIr".to_string())?;

    let mut klm_bytes = Vec::with_capacity(64 * 8);
    klm_bytes.extend_from_slice(&pack_texel([0.052, 0.052, 0.052, 1.0]));
    for _ in 1..64 {
        klm_bytes.extend_from_slice(&pack_texel([0.0001, 0.0001, 0.0001, 1.0]));
    }
    let klm = TextureIr {
        encoding: Encoding::Rgba16Float,
        mips: vec![klm_bytes],
        ..stored.clone()
    };
    let dead_outlier = kjk_game::viewer::klm_is_dead(&klm, &stored);

    let mut lit_bytes = Vec::with_capacity(64 * 8);
    for _ in 0..64 {
        lit_bytes.extend_from_slice(&pack_texel([0.05, 0.05, 0.05, 1.0]));
    }
    let lit_klm = TextureIr {
        mips: vec![lit_bytes],
        ..klm
    };
    let keep_lit = !kjk_game::viewer::klm_is_dead(&lit_klm, &stored);
    sim::probe::check(
        dead_outlier && keep_lit,
        format!("dead_outlier={dead_outlier} keep_lit={keep_lit}"),
    )
}

#[cfg(feature = "probes")]
fn binary_cutout_promotion_guards_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Blending, TextureFacts};

    let binary = TextureFacts {
        alpha: true,
        binary_alpha: true,
        ..Default::default()
    };
    let soft = TextureFacts {
        alpha: true,
        binary_alpha: false,
        ..Default::default()
    };
    let bump = TextureFacts {
        bumpmap: Some("bump".into()),
        ..binary.clone()
    };
    let decal = TextureFacts {
        decal: true,
        ..binary.clone()
    };
    let water = TextureFacts {
        water_alpha: Some(1.0),
        ..binary.clone()
    };
    let weapon_or_worn_facts = [&binary];

    let classic = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, false, false),
        Some(&binary),
    );
    let enhanced_fence = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, false, true),
        Some(&binary),
    );
    let enhanced_skinned = promoted_surface(
        Surface::OpaqueAlpha,
        (0, true, 1.0, false, true),
        Some(&binary),
    );
    let enhanced_hint2 = promoted_surface(
        Surface::OpaqueAlpha,
        (2, false, 1.0, false, true),
        Some(&binary),
    );
    let enhanced_fading_whole = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, true, true),
        Some(&binary),
    );
    let enhanced_soft = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, false, true),
        Some(&soft),
    );
    let enhanced_bump = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, false, true),
        Some(&bump),
    );
    let enhanced_decal = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, false, true),
        Some(&decal),
    );
    let enhanced_water = promoted_surface(
        Surface::OpaqueAlpha,
        (0, false, 1.0, false, true),
        Some(&water),
    );

    let weapon_base = kjk_game::surface::weapon_surface(
        kjk_game::surface::surface_for_lighting(
            (0, false),
            1.0,
            (Some(&binary), &weapon_or_worn_facts),
            true,
        ),
        &weapon_or_worn_facts,
        true,
    );
    let weapon_after = promoted_surface(weapon_base, (0, false, 1.0, false, true), Some(&binary));

    let worn_base = kjk_game::surface::worn_surface(
        kjk_game::surface::surface_for_lighting(
            (0, false),
            1.0,
            (Some(&binary), &weapon_or_worn_facts),
            true,
        ),
        &weapon_or_worn_facts,
        true,
        0,
    );
    let worn_after = promoted_surface(worn_base, (0, false, 1.0, false, true), Some(&binary));

    let saber_facts = TextureFacts {
        alpha: true,
        binary_alpha: true,
        blending: Blending::Default,
        ..Default::default()
    };
    let saber_surf =
        kjk_game::surface::surface((0, false), 1.0, (Some(&saber_facts), &[&saber_facts]));

    let ok = classic == Surface::OpaqueAlpha
        && enhanced_fence == Surface::Cutout
        && enhanced_skinned == Surface::OpaqueAlpha
        && enhanced_hint2 == Surface::OpaqueAlpha
        && enhanced_fading_whole == Surface::OpaqueAlpha
        && enhanced_soft == Surface::OpaqueAlpha
        && enhanced_bump == Surface::OpaqueAlpha
        && enhanced_decal == Surface::OpaqueAlpha
        && enhanced_water == Surface::OpaqueAlpha
        && weapon_after == Surface::Opaque
        && worn_after == Surface::Opaque
        && saber_surf == Surface::OpaqueAlpha;
    sim::probe::check(
        ok,
        format!(
            "classic={classic:?} fence={enhanced_fence:?} fading_whole={enhanced_fading_whole:?} weapon={weapon_after:?} worn={worn_after:?}"
        ),
    )
}

#[cfg(feature = "probes")]
fn mode_swap_restores_classic_cutout_probe() -> Result<String, String> {
    use asset_odyssey::model::ModelIr;
    use asset_odyssey::texture::TextureIr;
    use bevy::ecs::system::SystemState;
    use fmt_odyssey::mdl::{Face, Mesh as MdlMesh, Model, Node};
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        let px = (y * 16) * 4;
        rgba[px..px + 4].copy_from_slice(&[200, 200, 200, 255]);
    }
    let fence_ir = TextureIr::from_texture(
        &Texture {
            format: PixelFormat::Rgba8,
            layers: vec![vec![Mip {
                width: 16,
                height: 16,
                data: rgba,
            }]],
            cube: false,
            txi: Txi::default(),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: false,
            header_key: None,
        },
        None,
    )
    .ok_or_else(|| "fence TextureIr failed".to_string())?;
    if !fence_ir.facts.binary_alpha {
        return Err("expected binary_alpha=true on 1px fence".to_string());
    }

    let mdl_mesh = MdlMesh {
        bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        textures: ["fence".into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv2: Vec::new(),
        faces: vec![Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [0xffff; 3],
            vertices: [0, 1, 2],
        }],
        indices: Vec::new(),
        skin: None,
        dangly: None,
        aabb: None,
        saber: false,
    };
    let model = Model {
        name: "fence_model".to_string(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        radius: 1.0,
        animation_scale: 1.0,
        root: Node {
            flags: 0x0021,
            number: 0,
            name: "fence_mesh".to_string(),
            position: [0.0; 3],
            orientation: [0.0, 0.0, 0.0, 1.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: Some(mdl_mesh),
            children: Vec::new(),
            animated: false,
        },
        animations: Vec::new(),
    };
    let placed = Placed::at(ModelIr::from_model(&model), [0.0; 3]);

    let mut textures = BTreeMap::new();
    textures.insert("fence".to_string(), fence_ir);

    let mut app = crate::render_hub::scene_app();
    let mut prepasses = kjk_game::prepasses::Prepasses::default();
    prepasses.depth = kjk_game::prepasses::DepthCoverage::Full;
    prepasses.motion = true;
    app.add_plugins(crate::motion_proxy::MotionProxyPlugin)
        .init_resource::<AnimatedMaterials>()
        .insert_resource(kjk_game::rolloff::LightingMode::Enhanced)
        .insert_resource(prepasses)
        .add_systems(Update, sync_lighting_mode_materials);

    let (mat_id, rescaled_fb) = {
        let world = app.world_mut();
        let mut state: SystemState<(ModelAssets, Commands)> = SystemState::new(world);
        let root = world
            .spawn((Transform::IDENTITY, Visibility::Inherited))
            .id();
        let mut adopted = AnimatedMaterials::default();
        let mat_id = {
            let (mut assets, mut commands) = state
                .get_mut(world)
                .map_err(|e| format!("system state: {e:?}"))?;
            let (images, mut stores) = assets.split();
            let mut spawner = Spawner::new(&textures, AreaLight::ambient([0.5; 3]), images);
            spawner.prepare_enhanced(true, images);
            let (_, _) = spawner.model(
                &mut commands,
                &mut stores,
                (&placed, 0, false),
                (root, Transform::IDENTITY),
            );
            let id = spawner
                .mode_swapped
                .first()
                .map(|entry| entry.id)
                .ok_or_else(|| "expected ModeSwapped entry for binary cutout".to_string())?;
            adopted.adopt(&mut spawner);
            id
        };
        state.apply(world);
        let fb_len = adopted
            .mode_swapped
            .first()
            .and_then(|e| e.classic.base.as_ref())
            .is_none();
        *world.resource_mut::<AnimatedMaterials>() = adopted;
        let mesh_entities: Vec<Entity> = world
            .query_filtered::<Entity, With<Mesh3d>>()
            .iter(world)
            .collect();
        for entity in mesh_entities {
            world.entity_mut(entity).insert(Visibility::Inherited);
        }
        (mat_id, fb_len)
    };

    app.update();
    let enhanced_surface = app
        .world()
        .resource::<Assets<OdysseyMaterial>>()
        .get(mat_id)
        .map(|m| m.surface);
    let enhanced_has_tex = app
        .world()
        .resource::<Assets<OdysseyMaterial>>()
        .get(mat_id)
        .is_some_and(|m| m.base.is_some());
    let enhanced_proxies = app
        .world_mut()
        .query::<&crate::motion_proxy::MotionProxy>()
        .iter(app.world())
        .count();

    app.world_mut()
        .insert_resource(kjk_game::rolloff::LightingMode::Classic);
    app.update();
    let classic_surface = app
        .world()
        .resource::<Assets<OdysseyMaterial>>()
        .get(mat_id)
        .map(|m| m.surface);
    let classic_has_tex = app
        .world()
        .resource::<Assets<OdysseyMaterial>>()
        .get(mat_id)
        .is_some_and(|m| m.base.is_some());
    let classic_inactive_cleared = app
        .world()
        .resource::<AnimatedMaterials>()
        .mode_swapped
        .first()
        .is_some_and(|e| e.enhanced.base.is_none());
    let classic_proxies = app
        .world_mut()
        .query::<&crate::motion_proxy::MotionProxy>()
        .iter(app.world())
        .count();

    app.update();
    let diag = {
        let total = app
            .world_mut()
            .query::<(&Mesh3d, &MeshMaterial3d<OdysseyMaterial>)>()
            .iter(app.world())
            .count();
        let matched = app
            .world_mut()
            .query::<(
                &Mesh3d,
                &MeshMaterial3d<OdysseyMaterial>,
                &GlobalTransform,
                &InheritedVisibility,
            )>()
            .iter(app.world())
            .count();
        let wants = app
            .world()
            .resource::<Assets<OdysseyMaterial>>()
            .get(mat_id)
            .is_some_and(|m| m.wants_proxy_with(false));
        format!("total={total} matched={matched} wants={wants}")
    };
    let roundtrip_proxies = classic_proxies;
    app.world_mut()
        .insert_resource(kjk_game::rolloff::LightingMode::Enhanced);
    app.update();
    let roundtrip_surface = app
        .world()
        .resource::<Assets<OdysseyMaterial>>()
        .get(mat_id)
        .map(|m| m.surface);
    let end_proxies = app
        .world_mut()
        .query::<&crate::motion_proxy::MotionProxy>()
        .iter(app.world())
        .count();

    let ok = rescaled_fb
        && enhanced_surface == Some(Surface::Cutout)
        && enhanced_has_tex
        && enhanced_proxies == 0
        && classic_surface == Some(Surface::OpaqueAlpha)
        && classic_has_tex
        && classic_inactive_cleared
        && roundtrip_proxies == 1
        && roundtrip_surface == Some(Surface::Cutout)
        && end_proxies == 0;
    sim::probe::check(
        ok,
        format!(
            "enhanced=({enhanced_surface:?}, proxies={enhanced_proxies}) classic=({classic_surface:?}, proxies={roundtrip_proxies}, cleared={classic_inactive_cleared}, {diag}) roundtrip=({roundtrip_surface:?}, proxies={end_proxies})"
        ),
    )
}

#[cfg(feature = "probes")]
fn mip0_untouched_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr, made_mips};

    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        let px = (y * 16) * 4;
        rgba[px..px + 4].copy_from_slice(&[200, 200, 200, 255]);
    }
    let orig_rgba = rgba.clone();
    let mut ir = TextureIr {
        width: 16,
        height: 16,
        encoding: Encoding::Rgba8,
        mips: made_mips(rgba, 16, 16),
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            binary_alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    ir.rescale_alpha_mips_for_coverage(kjk_game::surface::PUNCH_THROUGH_CUT, 2.5);
    let rgba_ok = ir.mips[0] == orig_rgba;

    // 8x8 BC3 test (4 blocks per mip 0, 1 block per mip 1).
    let mut bc3_mip0 = Vec::new();
    for i in 0..4 {
        let a = if i % 2 == 0 { 255 } else { 0 };
        bc3_mip0.extend_from_slice(&[a, a, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    let orig_bc3 = bc3_mip0.clone();
    let bc3_mip1 = vec![80, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut bc3_ir = TextureIr {
        width: 8,
        height: 8,
        encoding: Encoding::Bc3,
        mips: vec![bc3_mip0, bc3_mip1],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    bc3_ir.rescale_alpha_mips_for_coverage(kjk_game::surface::PUNCH_THROUGH_CUT, 2.5);
    let bc3_ok = bc3_ir.mips[0] == orig_bc3;
    sim::probe::check(rgba_ok && bc3_ok, format!("rgba={rgba_ok} bc3={bc3_ok}"))
}

#[cfg(feature = "probes")]
fn bc3_in_place_mode_safety_probe() -> Result<String, String> {
    use asset_odyssey::texture::{decode_bc3_alpha_block, rewrite_bc3_alpha_block};

    // Case 1: 8-value block where a0 clamps to 255 while a1 remains < 255:
    // texel 0 = idx 0, texel 1 = idx 1, texel 2 = idx 2 => 0 | (1 << 3) | (2 << 6) = 0x88.
    let blk1 = [220u8, 120, 0x88, 0, 0, 0, 0, 0];
    let rew1 = rewrite_bc3_alpha_block(&blk1, 2.0);
    let dec1 = decode_bc3_alpha_block(&rew1);
    let case1 =
        rew1[0] == 255 && rew1[1] == 240 && dec1[0] == 255 && dec1[1] == 240 && dec1[2] > 240;

    // Case 2: 8-value block where BOTH clamp to 255: must zero indices so no literal 6 (= 0) appears.
    let blk2 = [200u8, 180, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    let rew2 = rewrite_bc3_alpha_block(&blk2, 2.0);
    let dec2 = decode_bc3_alpha_block(&rew2);
    let case2 = rew2 == [255, 255, 0, 0, 0, 0, 0, 0] && dec2.iter().all(|&a| a == 255);

    // Case 3: 8-value block where a0' == a1' < 255: keeps 8-value mode (a0' > a1').
    let blk3 = [101u8, 100, 0x49, 0x92, 0x24, 0, 0, 0];
    let rew3 = rewrite_bc3_alpha_block(&blk3, 1.004);
    let case3 = rew3[0] > rew3[1] && rew3[2..8] == blk3[2..8];

    // Case 4: 6-value mode preserves literal index 6 (0) and literal index 7 (255).
    // texel 0 = idx 6 (0b110), texel 1 = idx 7 (0b111) => byte0 = 0b11_111_110 = 0xFE?
    // texel0 = 6 (bits 0..2), texel1 = 7 (bits 3..5) => (7 << 3) | 6 = 62 (0x3E)
    let blk4 = [100u8, 200, 0x3E, 0, 0, 0, 0, 0];
    let rew4 = rewrite_bc3_alpha_block(&blk4, 1.5);
    let dec4 = decode_bc3_alpha_block(&rew4);
    let case4 = rew4[0] <= rew4[1] && dec4[0] == 0 && dec4[1] == 255;

    sim::probe::check(
        case1 && case2 && case3 && case4,
        format!("c1={case1} c2={case2} c3={case3} c4={case4}"),
    )
}

#[cfg(feature = "probes")]
fn thin_fence_distant_coverage_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr, made_mips};

    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        let px = (y * 16) * 4;
        rgba[px..px + 4].copy_from_slice(&[255, 255, 255, 255]);
    }
    let stock_mips = made_mips(rgba, 16, 16);
    let cov = |mip: &[u8]| {
        let hits = mip.as_chunks::<4>().0.iter().filter(|p| p[3] > 89).count();
        hits as f32 / (mip.len() / 4) as f32
    };
    let stock_m2 = cov(&stock_mips[2]);
    let mut ir = TextureIr {
        width: 16,
        height: 16,
        encoding: Encoding::Rgba8,
        mips: stock_mips,
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            binary_alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    ir.rescale_alpha_mips_for_coverage(kjk_game::surface::PUNCH_THROUGH_CUT, 2.5);
    let m0 = cov(&ir.mips[0]);
    let m2 = cov(&ir.mips[2]);

    // Also test a 2px-wide bar across mip 2 and mip 3 within max_scale = 2.5.
    let mut bar2 = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..2 {
            let px = (y * 16 + x) * 4;
            bar2[px..px + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let bar2_stock = made_mips(bar2, 16, 16);
    let bar2_stock_m3 = cov(&bar2_stock[3]);
    let mut bar2_ir = TextureIr {
        width: 16,
        height: 16,
        encoding: Encoding::Rgba8,
        mips: bar2_stock,
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            binary_alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    bar2_ir.rescale_alpha_mips_for_coverage(kjk_game::surface::PUNCH_THROUGH_CUT, 2.5);
    let bar2_m3 = cov(&bar2_ir.mips[3]);

    let ok = (m0 - 0.0625).abs() < 1e-4
        && stock_m2 == 0.0
        && m2 >= m0
        && bar2_stock_m3 == 0.0
        && bar2_m3 > 0.0;
    sim::probe::check(
        ok,
        format!(
            "m0={m0:.4} stock_m2={stock_m2:.4} rescaled_m2={m2:.4} bar2_stock_m3={bar2_stock_m3:.4} bar2_rescaled_m3={bar2_m3:.4}"
        ),
    )
}

#[cfg(feature = "probes")]
fn shared_images_variant_isolation_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr, made_mips};
    use std::borrow::Cow;

    use kjk_game::scene::rescaled_cutout_ir;

    let ir = TextureIr {
        width: 4,
        height: 4,
        encoding: Encoding::Rgba8,
        mips: made_mips(vec![255; 4 * 4 * 4], 4, 4),
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let shared = SharedImages::default();
    let mut images = Assets::<Image>::default();
    let h0 = shared.image("fence", &ir, &mut images);
    let h1 = shared.image_variant(
        "fence",
        1,
        || {
            Cow::Owned(rescaled_cutout_ir(
                &ir,
                kjk_game::surface::PUNCH_THROUGH_CUT,
            ))
        },
        &mut images,
    );
    let h0_cached = shared.image("fence", &ir, &mut images);
    let h1_cached = shared.image_variant("fence", 1, || Cow::Borrowed(&ir), &mut images);
    let ok = h0.id() != h1.id() && h0.id() == h0_cached.id() && h1.id() == h1_cached.id();
    sim::probe::check(ok, format!("h0={:?} h1={:?}", h0.id(), h1.id()))
}

#[cfg(feature = "probes")]
fn flipbook_cutout_rescaled_all_frames_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr, made_mips};

    let mut frame = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        let px = (y * 16) * 4;
        frame[px..px + 4].copy_from_slice(&[255, 255, 255, 255]);
    }
    let m0 = made_mips(frame.clone(), 16, 16);
    let m1 = made_mips(frame, 16, 16);
    let mut ir = TextureIr {
        width: 16,
        height: 16,
        encoding: Encoding::Rgba8,
        mips: m0.clone(),
        cube: false,
        frames: 2,
        facts: TextureFacts {
            alpha: true,
            cycle: Some((2, 4.0)),
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: vec![m0, m1],
    };
    ir.rescale_alpha_mips_for_coverage(kjk_game::surface::PUNCH_THROUGH_CUT, 2.5);
    let cov = |mip: &[u8]| mip.as_chunks::<4>().0.iter().filter(|p| p[3] > 89).count();
    let ok = cov(&ir.frame_mips[0][2]) > 0
        && cov(&ir.frame_mips[1][2]) > 0
        && ir.frame_mips[0] == ir.frame_mips[1];
    sim::probe::check(
        ok,
        format!(
            "f0={} f1={}",
            cov(&ir.frame_mips[0][2]),
            cov(&ir.frame_mips[1][2])
        ),
    )
}

/// A 4×4 opaque grey texture, for the batching probes.
#[cfg(feature = "probes")]
fn batching_probe_texture() -> TextureIr {
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;
    TextureIr::from_texture(
        &Texture {
            format: PixelFormat::Rgb8,
            layers: vec![vec![Mip {
                width: 4,
                height: 4,
                data: vec![180; 4 * 4 * 3],
            }]],
            cube: false,
            txi: Txi::default(),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: true,
            header_key: None,
        },
        None,
    )
    .expect("the probe texture builds")
}

/// A node of a batching probe's model: `name` under `parent`, moved by `x` metres.
#[cfg(feature = "probes")]
fn batching_probe_node(name: &str, parent: Option<usize>, x: f32) -> asset_odyssey::model::NodeIr {
    asset_odyssey::model::NodeIr {
        name: name.into(),
        parent,
        translation: [x, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: asset_odyssey::model::IDENTITY,
        animated: false,
    }
}

/// One triangle on `node`, textured "wall", at `alpha`.
#[cfg(feature = "probes")]
fn batching_probe_mesh(node: usize, alpha: f32) -> asset_odyssey::model::MeshIr {
    asset_odyssey::model::MeshIr {
        node,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: Some("wall".into()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: true,
        self_illum: [0.0; 3],
        alpha,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

/// A static model of `nodes` and `meshes` with `animations`, for the batching probes.
#[cfg(feature = "probes")]
fn batching_probe_model(
    nodes: Vec<asset_odyssey::model::NodeIr>,
    meshes: Vec<asset_odyssey::model::MeshIr>,
    animations: Vec<asset_odyssey::anim::AnimationIr>,
) -> Placed {
    let mut placed = Placed::at(
        asset_odyssey::model::ModelIr {
            id: 0,
            name: "probe_model".into(),
            supermodel: None,
            nodes,
            meshes,
            lights: Vec::new(),
            emitters: Vec::new(),
            animations,
            animation_scale: 1.0,
            affected_by_fog: false,
            refusals: Vec::new(),
            folded: Vec::new(),
            face: None,
        },
        [0.0; 3],
    );
    placed.is_static = true;
    placed
}

/// A clip named "default" that turns the node `node`.
#[cfg(feature = "probes")]
fn batching_probe_clip(node: &str) -> asset_odyssey::anim::AnimationIr {
    asset_odyssey::anim::AnimationIr {
        name: "default".into(),
        length: 1.0,
        transition: 0.0,
        root: None,
        tracks: vec![asset_odyssey::anim::NodeTrack {
            node: node.into(),
            positions: Vec::new(),
            orientations: vec![(0.0, [0.0, 0.0, 0.0, 1.0])],
        }],
        settings: Vec::new(),
        events: Vec::new(),
    }
}

/// Spawns `models` (each with its index and whether it is a room, at its
/// own offset) through one `Spawner` that `setup` prepares, and gives the
/// world and what `read` reads off the spawner's tally.
#[cfg(feature = "probes")]
fn batching_probe_spawn<T>(
    setup: impl FnOnce(&mut Spawner),
    models: &[(&Placed, usize, bool, Transform)],
    read: impl FnOnce(&Tally) -> T,
) -> (World, T) {
    use bevy::ecs::system::SystemState;
    let textures = BTreeMap::from([("wall".to_string(), batching_probe_texture())]);
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<Image>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<ShaderBuffer>>();
    world.init_resource::<kjk_game::dangly::SwaySlots>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();
    world.init_resource::<crate::saber_capsule::Looks>();
    let root = world.spawn(Transform::IDENTITY).id();
    let mut state: SystemState<(Commands, ModelAssets)> = SystemState::new(&mut world);
    let read = {
        let (mut commands, mut assets) = state.get_mut(&mut world).expect("the probe's assets");
        let (images, mut stores) = assets.split();
        let mut spawner = Spawner::new(&textures, AreaLight::ambient([0.5; 3]), images);
        setup(&mut spawner);
        for &(placed, index, is_room, at) in models {
            spawner.model(
                &mut commands,
                &mut stores,
                (placed, index, is_room),
                (root, at),
            );
        }
        read(&spawner.tally)
    };
    state.apply(&mut world);
    (world, read)
}

/// The mesh entities `world` holds, each with its transform and mesh.
#[cfg(feature = "probes")]
fn batching_probe_meshes(world: &mut World) -> Vec<(Transform, Mesh, bool)> {
    let mut query = world.query::<(&Mesh3d, &Transform, Option<&crate::ray_structures::RayRoom>)>();
    let found: Vec<_> = query
        .iter(world)
        .map(|(mesh, at, ray)| (mesh.0.clone(), *at, ray.is_some()))
        .collect();
    let meshes = world.resource::<Assets<Mesh>>();
    found
        .into_iter()
        .filter_map(|(handle, at, ray)| Some((at, meshes.get(&handle)?.clone(), ray)))
        .collect()
}

/// A room of three opaque parts on three nodes: one merged mesh with every
/// triangle where its node holds it, its node entities pruned.
#[cfg(feature = "probes")]
fn room_merge_probe() -> Result<String, String> {
    let room = batching_probe_model(
        vec![
            batching_probe_node("root", None, 0.0),
            batching_probe_node("p1", Some(0), 2.0),
            batching_probe_node("p2", Some(0), 4.0),
        ],
        (0..3).map(|node| batching_probe_mesh(node, 1.0)).collect(),
        Vec::new(),
    );
    let (mut world, (parts, draws, pruned)) = batching_probe_spawn(
        |spawner| {
            spawner.room = Some(0);
            spawner.walled = true;
        },
        &[(&room, 0, true, Transform::IDENTITY)],
        |tally| {
            (
                tally.room_parts_merged,
                tally.room_merged_draws,
                tally.room_nodes_pruned,
            )
        },
    );
    let meshes = batching_probe_meshes(&mut world);
    let xs: Vec<f32> = meshes
        .iter()
        .filter_map(|(_, mesh, _)| mesh.attribute(Mesh::ATTRIBUTE_POSITION)?.as_float3())
        .flat_map(|positions| positions.iter().map(|p| p[0]))
        .collect();
    let placed_right = xs.iter().copied().fold(f32::MIN, f32::max) == 5.0;
    let ray = meshes.iter().all(|(_, _, ray)| *ray);
    let triangles: usize = (meshes.iter())
        .filter_map(|(_, mesh, _)| mesh.indices().map(|indices| indices.len() / 3))
        .sum();
    let transforms = world.query::<&Transform>().iter(&world).count();
    sim::probe::check(
        parts == 3
            && draws == 1
            && pruned == 3
            && meshes.len() == 1
            && triangles == 3
            && placed_right
            && ray
            && transforms == 3,
        format!(
            "parts={parts} draws={draws} pruned={pruned} meshes={} triangles={triangles} \
             placed_right={placed_right} ray={ray} transforms={transforms}",
            meshes.len()
        ),
    )
}

/// A room whose fan node a clip turns, with a see-through part: the fan and
/// its blade keep meshes of their own, and so does the see-through part.
#[cfg(feature = "probes")]
fn dynamic_and_transparent_unmerged_probe() -> Result<String, String> {
    let room = batching_probe_model(
        vec![
            batching_probe_node("root", None, 0.0),
            batching_probe_node("fan", Some(0), 1.0),
            batching_probe_node("fan_blade", Some(1), 0.5),
        ],
        vec![
            batching_probe_mesh(0, 0.5),
            batching_probe_mesh(1, 1.0),
            batching_probe_mesh(2, 1.0),
        ],
        vec![batching_probe_clip("fan")],
    );
    let dynamic = dynamic_nodes(&room, &Default::default());
    let (mut world, draws) = batching_probe_spawn(
        |spawner| spawner.room = Some(0),
        &[(&room, 0, true, Transform::IDENTITY)],
        |tally| tally.room_merged_draws,
    );
    let meshes = batching_probe_meshes(&mut world).len();
    sim::probe::check(
        dynamic == [false, true, true] && draws == 0 && meshes == 3,
        format!("dynamic={dynamic:?} merged_draws={draws} meshes={meshes}"),
    )
}

/// A room with no clips and a see-through part: its nodes are pruned, and
/// the see-through part hangs from the model's root at its node's place.
#[cfg(feature = "probes")]
fn pruned_room_see_through_probe() -> Result<String, String> {
    let room = batching_probe_model(
        vec![
            batching_probe_node("root", None, 0.0),
            batching_probe_node("glass", Some(0), 2.0),
        ],
        vec![batching_probe_mesh(0, 1.0), batching_probe_mesh(1, 0.5)],
        Vec::new(),
    );
    let (mut world, pruned) = batching_probe_spawn(
        |spawner| spawner.room = Some(0),
        &[(&room, 0, true, Transform::IDENTITY)],
        |tally| tally.room_nodes_pruned,
    );
    let meshes = batching_probe_meshes(&mut world);
    let glass_at = (meshes.iter())
        .find(|(at, _, _)| at.translation != Vec3::ZERO)
        .map(|(at, _, _)| at.translation);
    sim::probe::check(
        pruned == 2 && meshes.len() == 2 && glass_at == Some(Vec3::new(2.0, 0.0, 0.0)),
        format!(
            "pruned={pruned} meshes={} glass_at={glass_at:?}",
            meshes.len()
        ),
    )
}

/// A placeable whose lid node a conversation's stunt clip names: the lid
/// keeps a mesh of its own, so the cutscene can still move it.
#[cfg(feature = "probes")]
fn stunt_node_unmerged_probe() -> Result<String, String> {
    let chest = batching_probe_model(
        vec![
            batching_probe_node("root", None, 0.0),
            batching_probe_node("base", Some(0), 0.0),
            batching_probe_node("lid", Some(0), 1.0),
        ],
        (0..3).map(|node| batching_probe_mesh(node, 1.0)).collect(),
        Vec::new(),
    );
    let (mut world, draws) = batching_probe_spawn(
        |spawner| {
            spawner.merge_prop = true;
            spawner.stunt_nodes = clip_node_names(&batching_probe_clip("LID")).collect();
        },
        &[(&chest, 0, false, Transform::IDENTITY)],
        |tally| tally.prop_merged_draws,
    );
    let meshes = batching_probe_meshes(&mut world).len();
    sim::probe::check(
        draws == 1 && meshes == 2,
        format!("prop_merged_draws={draws} meshes={meshes}"),
    )
}

/// A probe mesh part: its positions, its second texture coordinates and
/// its triangles.
#[cfg(feature = "probes")]
type ProbeGrid = (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[u32; 3]>);

/// A grid of `side` by `side` quads, two triangles each, with a texture
/// coordinate of the second set at every vertex. The last triangle names a
/// vertex that does not exist, which gets the grey record.
#[cfg(feature = "probes")]
fn ray_tris_probe_grid(side: u32) -> ProbeGrid {
    let mut positions = Vec::new();
    let mut uv1 = Vec::new();
    for y in 0..=side {
        for x in 0..=side {
            let (fx, fy) = (x as f32, y as f32);
            positions.push([fx, fy, (fx * 0.37 + fy * 0.11).sin()]);
            uv1.push([fx / side as f32, fy / side as f32]);
        }
    }
    let row = side + 1;
    let mut triangles = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let a = y * row + x;
            triangles.push([a, a + 1, a + row]);
            triangles.push([a + 1, a + row + 1, a + row]);
        }
    }
    triangles.push([0, 1, row * row + 5]);
    (positions, uv1, triangles)
}

/// The ray records of a mesh part, made by `build_ray_tris`' own code in at
/// least two slices of at least 16 triangles on several threads, equal to
/// the bit those made whole on one thread. A second mesh of 8,193 triangles,
/// more than twice `RAY_TRIS_SLICE`, goes through `build_ray_tris` itself,
/// with two trailing indices that make no triangle, and its records equal
/// those made whole too. Every field of a record is compared. A record that depended on its
/// triangle's place in the whole mesh would differ here. The mesh has a
/// small texture of 4 by 4 texels, as a room surface with a texture
/// does, so the texture's path runs. On a machine whose threads give no
/// second slice, nothing is cut, and the probe fails and says so.
#[cfg(feature = "probes")]
fn ray_tris_slices_probe() -> Result<String, String> {
    use crate::ray_structures::RayTriLocal;
    let xform = Mat4::from_rotation_y(0.7) * Mat4::from_translation(Vec3::new(1.0, -2.0, 3.0));
    let tex = SmallTex {
        width: 4,
        height: 4,
        rgba: (0..64u32).map(|i| (i * 37 % 256) as u8).collect(),
    };
    let (self_illum, diffuse) = ([0.6, 0.3, 0.1], [0.8, 0.7, 0.5]);
    let whole_of = |positions: &[[f32; 3]], uv1: &[[f32; 2]], triangles: &[[u32; 3]]| {
        let lights = (self_illum, diffuse);
        ray_tris_of(positions, uv1, triangles, xform, Some(&tex), lights, true)
    };
    let bits = |record: &RayTriLocal| {
        let RayTriLocal {
            albedo_flags,
            emissive_rgb9e5,
            local_normal,
        } = *record;
        (
            albedo_flags,
            emissive_rgb9e5,
            local_normal.map(f32::to_bits),
        )
    };
    let differ = |a: &[RayTriLocal], b: &[RayTriLocal]| {
        (a.iter().zip(b))
            .filter(|(a, b)| bits(a) != bits(b))
            .count()
    };
    // Slices of at least 16 triangles, through build_ray_tris' own code.
    let (positions, uv1, triangles) = ray_tris_probe_grid(24);
    let indices: Vec<u32> = triangles.iter().flatten().copied().collect();
    let whole = whole_of(&positions, &uv1, &triangles);
    let mesh = (positions.as_slice(), uv1.as_slice(), xform, Some(&tex));
    let (sliced, slices) = build_ray_tris_cut(mesh, (self_illum, diffuse, true), &indices, 16);
    if slices < 2 {
        return Err(format!(
            "nothing was cut: this machine gave {slices} slice, so the records were not made on several threads"
        ));
    }
    let small_differ = differ(&whole, &sliced);
    // build_ray_tris itself, on more than twice RAY_TRIS_SLICE triangles,
    // with two trailing indices that make no triangle.
    let (positions, uv1, triangles) = ray_tris_probe_grid(64);
    let mut indices: Vec<u32> = triangles.iter().flatten().copied().collect();
    indices.extend([0, 1]);
    let big_whole = whole_of(&positions, &uv1, &triangles);
    let big = build_ray_tris(
        &positions,
        &uv1,
        &indices,
        xform,
        Some(&tex),
        self_illum,
        diffuse,
        true,
    );
    let big_differ = differ(&big_whole, &big);
    sim::probe::check(
        whole.len() == sliced.len()
            && small_differ == 0
            && triangles.len() >= 2 * RAY_TRIS_SLICE
            && big.len() == triangles.len()
            && big_differ == 0,
        format!(
            "small: triangles={} slices={slices} differ={small_differ}; big: triangles={} records={} differ={big_differ}",
            whole.len(),
            triangles.len(),
            big.len()
        ),
    )
}

/// Mesh data hashed in pieces of 256 bytes on several threads gives the
/// hash that the same pieces give when they are hashed one after another on
/// one thread. The probe writes that one-thread stream out by hand (the
/// number of buffers, their lengths, byte 1, the pieces' hashes), so it pins
/// the format of `hash_buffers_cut` on purpose: a change of that format must
/// change this probe too. Two copies of one mesh of more than 2 MB get one
/// key, and a mesh that differs from them by one vertex gets another.
#[cfg(feature = "probes")]
fn mesh_key_pieces_probe() -> Result<String, String> {
    let first: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
    let second: Vec<u8> = (0..1300u32).map(|i| (i * 13 % 239) as u8).collect();
    let buffers: [&[u8]; 2] = [&first, &second];
    let mut cut = blake3::Hasher::new();
    hash_buffers_cut(&mut cut, &buffers, 256);
    let mut one_thread = blake3::Hasher::new();
    one_thread.update(&(buffers.len() as u64).to_le_bytes());
    for buffer in buffers {
        one_thread.update(&(buffer.len() as u64).to_le_bytes());
    }
    one_thread.update(&[1]);
    for buffer in buffers {
        for piece in buffer.chunks(256) {
            one_thread.update(blake3::hash(piece).as_bytes());
        }
    }
    let pieces_equal = cut.finalize() == one_thread.finalize();
    let mesh = |moved: f32| {
        let positions: Vec<[f32; 3]> = (0..200_000u32)
            .map(|i| {
                [
                    i as f32,
                    (i % 97) as f32,
                    if i == 1234 { moved } else { 0.0 },
                ]
            })
            .collect();
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_indices(Indices::U32((0..199_998u32).collect()));
        mesh_cache_key(&mesh, RenderAssetUsages::default(), false, false)
    };
    let (a, b, c) = (mesh(0.0), mesh(0.0), mesh(0.5));
    sim::probe::check(
        pieces_equal && a == b && a != c,
        format!(
            "pieces_equal={pieces_equal} copies_share={} moved_differs={}",
            a == b,
            a != c
        ),
    )
}

/// Five copies of one placeable: one shared mesh for all of them.
#[cfg(feature = "probes")]
fn mesh_cache_dedup_probe() -> Result<String, String> {
    let crate_model = batching_probe_model(
        vec![
            batching_probe_node("root", None, 0.0),
            batching_probe_node("lid", Some(0), 1.0),
        ],
        vec![batching_probe_mesh(0, 1.0), batching_probe_mesh(1, 1.0)],
        Vec::new(),
    );
    let copies: Vec<_> = (0..5)
        .map(|index| {
            let at = Transform::from_xyz(index as f32 * 2.0, 0.0, 0.0);
            (&crate_model, index, false, at)
        })
        .collect();
    let (mut world, (merged, hits)) = batching_probe_spawn(
        |spawner| spawner.merge_prop = true,
        &copies,
        |tally| (tally.prop_merged_draws, tally.mesh_cache_hits),
    );
    let unique: BTreeSet<AssetId<Mesh>> = world
        .query::<&Mesh3d>()
        .iter(&world)
        .map(|mesh| mesh.0.id())
        .collect();
    sim::probe::check(
        merged == 5 && hits == 4 && unique.len() == 1,
        format!(
            "prop_merged={merged} cache_hits={hits} unique_meshes={}",
            unique.len()
        ),
    )
}

/// The frame a flip-book of `count` frames at `fps` shows `seconds` in. As
/// TSL's executable plays one (its cycling texture controller), each frame
/// shows for `1 / fps` seconds, then the next, back to the first after the
/// last.
pub fn flipbook_frame(count: usize, fps: f32, seconds: f32) -> usize {
    let frames = count as f32;
    let at = (seconds * fps).rem_euclid(frames);
    (at.floor() as usize).min(count.saturating_sub(1))
}

/// Puts back the sRGB space of every view made by `encoded_view`, after Bevy
/// resolved it to linear. The clear and the final copy to the window read it.
fn keep_encoded_views(mut views: Query<&mut ResolvedCompositingSpace, With<EncodedView>>) {
    for mut space in &mut views {
        if space.0 != Some(CompositingSpace::Srgb) {
            space.0 = Some(CompositingSpace::Srgb);
        }
    }
}

/// Where a mesh of `placed` is kept. A skinned mesh stays in main memory
/// too: a cut reads it (`severing`), and so do a body's marks
/// (`body_marks`), a head's too. Every other mesh is kept only where it is
/// drawn.
pub fn mesh_usage(
    placed: &Placed,
    part: &asset_odyssey::model::MeshIr,
    creature: bool,
) -> RenderAssetUsages {
    if creature || part.skin.is_some() || placed.attach.is_some() {
        RenderAssetUsages::default()
    } else {
        RenderAssetUsages::RENDER_WORLD
    }
}

/// A see-through mesh's triangles grouped into the pieces that touch (share
/// a corner's place, to the millimetre), each piece its triangles' corner
/// indices in their order: a room's light panels, each one apart. One piece
/// when they all touch, or when there would be more than `MOST_PIECES`
/// (scattered glints are not worth a draw each).
fn see_through_pieces(positions: &[[f32; 3]], indices: &[u32]) -> Vec<Vec<u32>> {
    const MOST_PIECES: usize = 64;
    let triangles = indices.len() / 3;
    let mut parent: Vec<usize> = (0..triangles).collect();
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    let mut first_at: std::collections::HashMap<[i32; 3], usize> = Default::default();
    for (triangle, corners) in indices.as_chunks::<3>().0.iter().enumerate() {
        for &corner in corners {
            let Some(p) = positions.get(corner as usize) else {
                continue;
            };
            let key = p.map(|axis| (axis * 1000.0).round() as i32);
            let other = *first_at.entry(key).or_insert(triangle);
            let (a, b) = (root(&mut parent, triangle), root(&mut parent, other));
            parent[a] = b;
        }
    }
    let mut pieces: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for (triangle, corners) in indices.as_chunks::<3>().0.iter().enumerate() {
        let at = root(&mut parent, triangle);
        pieces.entry(at).or_default().extend_from_slice(corners);
    }
    if pieces.len() > MOST_PIECES {
        return vec![indices.to_vec()];
    }
    pieces.into_values().collect()
}

/// Whether a creature mesh may inherit its object's fallback `WornEnvMap`
/// (`cm_baremetal` / area `DefaultEnvMap`).
fn allows_worn_envmap(facts: &TextureFacts, transparency_hint: u32) -> bool {
    facts.envmap.is_none()
        && !facts.all_transparent
        && facts.blending != asset_odyssey::texture::Blending::PunchThrough
        && transparency_hint <= 1
}

#[cfg(feature = "probes")]
pub fn allows_worn_envmap_probe(facts: &TextureFacts, transparency_hint: u32) -> bool {
    allows_worn_envmap(facts, transparency_hint)
}

/// Bevy end-to-end check of `forget_scene_textures`, `own_fx` emitter texture
/// retention, stripped-texture upload fallback, and Studio `KeepSceneTexturePixels`
/// opt-out (invoked by `world streaming m1` probes).
#[cfg(feature = "probes")]
pub fn verify_pruning_invariants() -> Result<String, String> {
    use kjk_game::model_fx::{Emitter, ModelFx};
    use kjk_game::viewer::{GrassPatch, LoadedScene, OwnFx, Plays, SceneGrass};

    fn rgba_tex(side: u32, fill: u8) -> TextureIr {
        TextureIr {
            width: side,
            height: side,
            encoding: Encoding::Rgba8,
            mips: vec![vec![fill; (side * side * 4) as usize]],
            cube: false,
            frames: 1,
            faces: Vec::new(),
            frame_mips: Vec::new(),
            facts: Default::default(),
        }
    }

    let mut scene = LoadedScene::default();
    scene
        .textures
        .insert("room_diffuse".into(), rgba_tex(128, 200));
    scene
        .textures
        .insert("grass_blades".into(), rgba_tex(32, 180));
    scene.textures.insert("grass_lm".into(), rgba_tex(32, 120));
    scene.textures.insert("fx_spark".into(), rgba_tex(32, 255));
    scene
        .stored_lightmaps
        .insert("room_lm".into(), rgba_tex(64, 90));
    scene.grass = Some(SceneGrass {
        texture: "grass_blades".into(),
        missing_texture: false,
        quad_size: 0.5,
        ambient: Vec3::ONE,
        diffuse: Vec3::ONE,
        emissive: Vec3::ZERO,
        wind: 0.0,
        patches: vec![GrassPatch {
            room: 0,
            tufts: Vec::new(),
            lightmap: Some("grass_lm".into()),
        }],
    });
    let mut fx = ModelFx::default();
    fx.emitters.push(Emitter::test_emitter("fx_spark"));
    scene.own_fx.push(OwnFx {
        model: 0,
        plays: Plays::Body,
        chunks: Arc::new(BTreeMap::new()),
        fx: Arc::new(fx),
    });

    let mut app = App::new();
    app.init_resource::<SceneTextures>()
        .init_resource::<AnimatedMaterials>()
        .init_resource::<ActiveScenes>()
        .init_resource::<PrimarySceneRev>()
        .add_systems(Update, forget_scene_textures);
    let cell = kjk_game::scene::set_primary_scene_world(app.world_mut(), Box::new(scene));
    if let Some(entry) = app
        .world_mut()
        .resource_mut::<ActiveScenes>()
        .entry_mut(cell)
    {
        entry.state = CellRenderState::Active;
    }
    app.update();

    let loaded = app
        .world()
        .resource::<ActiveScenes>()
        .primary()
        .expect("primary");
    if !loaded.stored_lightmaps.is_empty()
        || !loaded.textures["room_diffuse"].mips.is_empty()
        || loaded.textures["grass_blades"].mips.is_empty()
        || loaded.textures["grass_lm"].mips.is_empty()
        || loaded.textures["fx_spark"].mips.is_empty()
    {
        return Err("forget_scene_textures retention/pruning mismatch".into());
    }
    let fallback = kjk_game::scene::material_image(&loaded.textures["room_diffuse"]);
    if fallback.texture_descriptor.mip_level_count != 1
        || fallback.data.as_ref().is_none_or(Vec::is_empty)
    {
        return Err("stripped texture upload fallback produced invalid mip count".into());
    }
    // This fallback was wanted. The probes after this one refuse to start with
    // any counted.
    kjk_game::scene::reset_upload_fallback_count();

    let mut studio_scene = LoadedScene::default();
    studio_scene
        .textures
        .insert("room_diffuse".into(), rgba_tex(64, 150));
    let mut studio_app = App::new();
    studio_app
        .init_resource::<SceneTextures>()
        .init_resource::<AnimatedMaterials>()
        .init_resource::<ActiveScenes>()
        .init_resource::<PrimarySceneRev>()
        .insert_resource(kjk_game::scene::KeepSceneTexturePixels)
        .add_systems(Update, forget_scene_textures);
    let scell =
        kjk_game::scene::set_primary_scene_world(studio_app.world_mut(), Box::new(studio_scene));
    if let Some(entry) = studio_app
        .world_mut()
        .resource_mut::<ActiveScenes>()
        .entry_mut(scell)
    {
        entry.state = CellRenderState::Active;
    }
    studio_app.update();
    let studio_sc = studio_app
        .world()
        .resource::<ActiveScenes>()
        .primary()
        .expect("studio primary");
    if studio_sc.textures["room_diffuse"].mips.is_empty() {
        return Err("KeepSceneTexturePixels failed to preserve Studio pixels".into());
    }
    Ok("rooms pruned, grass/lightmaps/own_fx emitters retained, 1x1 fallback valid, Studio opt-out preserved".into())
}

/// End-to-end Bevy verification that a standalone view (`gui_scene`-style
/// `view_shared` with `RenderCell::NONE`) spawning a model from a scene whose
/// CPU pixels were stripped by `forget_scene_textures` reuses live GPU images
/// with `upload_fallback_count == 0`, preserves cubemap envmap & tangent normal
/// classification, and tags no `CellMember`.
#[cfg(feature = "probes")]
pub fn verify_post_strip_sharing_invariants() -> Result<String, String> {
    use asset_odyssey::model::{MeshIr, ModelIr, NodeIr};
    use asset_odyssey::texture::TextureFacts;
    use bevy::ecs::system::SystemState;

    fn solid_tex(side: u32, px: [u8; 4]) -> TextureIr {
        let mut data = Vec::with_capacity((side * side * 4) as usize);
        for _ in 0..(side * side) {
            data.extend_from_slice(&px);
        }
        TextureIr {
            width: side,
            height: side,
            encoding: Encoding::Rgba8,
            mips: vec![data],
            cube: false,
            frames: 1,
            facts: TextureFacts::default(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
        }
    }

    let mut diffuse = solid_tex(4, [210, 180, 140, 255]);
    diffuse.facts.envmap = Some("cm_hero".into());
    diffuse.facts.bumpmap = Some("hero_n".into());
    let mut bump = solid_tex(4, [128, 128, 255, 255]);
    bump.cache_tangent_normal();
    let face = vec![vec![190u8; 4 * 4 * 4]];
    let env_cube = TextureIr {
        width: 4,
        height: 4,
        encoding: Encoding::Rgba8,
        mips: face.clone(),
        cube: true,
        frames: 1,
        facts: TextureFacts::default(),
        faces: vec![face; 6],
        frame_mips: Vec::new(),
    };

    let model_ir = ModelIr {
        id: 0,
        name: "hero".into(),
        supermodel: None,
        affected_by_fog: true,
        animation_scale: 1.0,
        nodes: vec![NodeIr {
            name: "root".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: asset_odyssey::model::IDENTITY,
            animated: false,
        }],
        meshes: vec![MeshIr {
            node: 0,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            uv2: Vec::new(),
            indices: vec![0, 1, 2],
            texture: Some("hero_d".into()),
            lightmap: None,
            diffuse: [1.0; 3],
            ambient: [1.0; 3],
            self_illum: [0.0; 3],
            alpha: 1.0,
            transparency_hint: 0,
            skinned: false,
            uv_scroll: None,
            skin: None,
            dangly: None,
            shadow: true,
            referenced: false,
        }],
        folded: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        face: None,
        refusals: Vec::new(),
    };
    let placed = Placed::at(model_ir, [0.0; 3]);

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<Image>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<ShaderBuffer>>();
    world.init_resource::<kjk_game::dangly::SwaySlots>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();
    world.init_resource::<crate::saber_capsule::Looks>();

    let mut scene_textures = BTreeMap::new();
    scene_textures.insert("hero_d".into(), diffuse);
    scene_textures.insert("hero_n".into(), bump);
    scene_textures.insert("cm_hero".into(), env_cube);
    let scene_shared = SharedImages::default();
    let world_parent = world.spawn_empty().id();
    let ui_parent = world.spawn_empty().id();
    let cell = RenderCell(kjk_game::vram_pool::StreamSlot(1));

    let mut state: SystemState<(Commands, ModelAssets)> = SystemState::new(&mut world);
    kjk_game::scene::reset_upload_fallback_count();
    {
        let (mut commands, mut assets) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        let (images, mut stores) = assets.split();
        let mut spawner = Spawner::sharing(
            &scene_textures,
            AreaLight::ambient([0.5; 3]),
            images,
            &scene_shared,
        );
        spawner.render_cell = cell;
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&placed, 0, true),
            (world_parent, Transform::IDENTITY),
        );
    }
    state.apply(&mut world);

    // Strip every texture in `scene_textures` as `forget_scene_textures` does.
    for tex in scene_textures.values_mut() {
        kjk_game::viewer::strip_texture_pixels(tex);
    }

    // Spawn a standalone GUI-style copy using snapshotted live handles + stripped metadata.
    let wanted: BTreeSet<String> = ["hero_d", "hero_n", "cm_hero"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let known = scene_shared.snapshot_ids(&wanted);
    let view_shared = SharedImages::default();
    {
        let (mut commands, mut assets) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        let (images, mut stores) = assets.split();
        for ((name, variant, frame), id) in known {
            if let Some(texture) = scene_textures.get(&name)
                && images.contains(id)
            {
                view_shared.seed_handle((&name, texture), variant, frame, id);
            }
        }
        let mut spawner = Spawner::sharing(
            &scene_textures,
            AreaLight::ambient([1.0; 3]),
            images,
            &view_shared,
        );
        // Standalone GUI view: `RenderCell::NONE`.
        spawner.render_cell = RenderCell::NONE;
        let _ = spawner.model(
            &mut commands,
            &mut stores,
            (&placed, usize::MAX, false),
            (ui_parent, Transform::IDENTITY),
        );
    }
    state.apply(&mut world);

    if kjk_game::scene::upload_fallback_count() != 0 {
        return Err(format!(
            "post-strip standalone spawn hit {} black fallback uploads",
            kjk_game::scene::upload_fallback_count()
        ));
    }

    let mut q = world.query::<(
        Entity,
        &MeshMaterial3d<OdysseyMaterial>,
        Option<&CellMember>,
    )>();
    let spawned: Vec<(Entity, AssetId<OdysseyMaterial>, bool)> = q
        .iter(&world)
        .map(|(entity, mat, member)| (entity, mat.0.id(), member.is_some()))
        .collect();
    let mut world_mat = None;
    let mut ui_mat = None;
    let mut ui_has_cell_member = false;
    let materials = world.resource::<Assets<OdysseyMaterial>>();
    let root_of = |mut e: Entity| {
        while let Some(parent) = world.get::<ChildOf>(e) {
            e = parent.parent();
        }
        e
    };
    for (entity, mat_id, has_member) in spawned {
        let root = root_of(entity);
        let Some(m) = materials.get(mat_id) else {
            continue;
        };
        if root == world_parent {
            world_mat = Some(m.clone());
        } else if root == ui_parent {
            ui_mat = Some(m.clone());
            if has_member {
                ui_has_cell_member = true;
            }
        }
    }
    let world_mat = world_mat.ok_or("world material missing")?;
    let ui_mat = ui_mat.ok_or("standalone UI material missing")?;
    if ui_has_cell_member {
        return Err("standalone GUI mesh was tagged with CellMember".into());
    }
    if ui_mat.base != world_mat.base {
        return Err("standalone UI material did not reuse world base Handle<Image>".into());
    }
    if ui_mat.envmap != world_mat.envmap
        || ui_mat.envmap.is_none()
        || ui_mat.sphere_envmap.is_some()
    {
        return Err("post-strip cubemap envmap was lost or misclassified as sphere envmap".into());
    }
    if ui_mat.bump_normal != world_mat.bump_normal || ui_mat.bump_normal.is_none() {
        return Err("post-strip bump/normal map handle was not reused".into());
    }
    if (ui_mat.params.flags & material::HAS_NORMAL_MAP) == 0
        || (world_mat.params.flags & material::HAS_NORMAL_MAP) == 0
    {
        return Err(
            "post-strip tangent normal map flag was not preserved on OdysseyMaterial".into(),
        );
    }
    Ok("standalone post-strip spawn reused base/cubemap/normal GPU handles with 0 fallbacks and no CellMember".into())
}
