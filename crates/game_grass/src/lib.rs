//! The area's grass, drawn as the games' executables draw it (EXE-NOTES
//! `GRASS_*`): one mesh per room (`viewer::GrassPatch`), a quad per cluster
//! standing upright on its point at the cluster's own turn (not facing the
//! camera), two-sided, a quarter of the area's texture each, alpha tested at
//! 0.4 and blended with depth writes on (`grass.wesl`).
//!
//! Its light is the texture times the room's lightmap under the cluster,
//! white where the room has no lightmap (the executable takes the room
//! mesh's vertex colours there). The area's grass colours are carried but
//! not applied: every K1 area with grass gives `Grass_Ambient` and
//! `Grass_Diffuse` 0 (danm14aa, kas_m25aa, unk_m41aa), and multiplying by
//! them would draw every tuft black, so the material's colours cannot reach
//! the texture's in K1. TSL's (white ambient and diffuse, a grey emissive,
//! handed to its vertex program) [verify].
//!
//! Each cluster fades by its own point's distance, whole to 15 m and linear
//! in the squared distance to nothing at 30 m (the executable fades a bin at
//! a time); past 30 m it is not drawn at all. Within 15 m its top edge sways
//! in the area's wind, easing to still from 12 m out: a gust in the vertex
//! shader rather than the executable's spring per quad. A room's grass shows
//! when the room does (`Culling::room_visible`) and the grass option
//! (`Display::grass`, on by default) is on; off, the patches are only hidden.
//!
//! Under Enhanced lighting each room's grass is cut into squares 16 m wide
//! on the ground (`chunks`), one entity each. The camera's frustum then
//! leaves out the squares it does not see. A square is also not drawn when
//! the camera is so far from it that every one of its tufts is past 30 m,
//! where the shader has faded them out (`chunk_range`). Enhanced lighting also
//! draws the grass texture with its mip levels' alpha scaled up, so distant
//! blades stay as thick as near ones (`grass_art`). Classic lighting keeps
//! one entity per room and the stock texture. `KJK_GRASS_CHUNKS=off` and
//! `KJK_GRASS_MIPS=off` turn the two changes off.
//!
//! Blended, the grass is not in Bevy's depth and motion prepass, so under
//! TAA or DLSS a swaying blade would move with the ground's motion behind
//! it and smear. While the scene camera has a motion prepass, each patch
//! has a motion twin (`GrassMotion`): the same mesh with an alpha-masked
//! copy of its material, drawn only in the prepass (`grass.wesl`), where it
//! writes the blades' motion, sway included, wherever the main pass's alpha
//! test lets them show and they are in front of the opaque scene.
//!
//! It writes no depth. The prepass's depth hides the opaque scene from the
//! main pass, so the ground behind a texel the grass blends would be
//! missing; even behind whole texels, since a nearer blade's see-through
//! fringe, drawn first, keeps a farther blade out of the main pass by its
//! depth (the grass is sorted by patch, not by blade), and the cleared
//! colour showed there as a pale halo round every near blade. So where
//! nothing opaque lies behind the grass (the sky), Bevy's background motion,
//! drawn where the prepass left no depth, takes the place of the blades',
//! and where blades overlap the last one drawn gives the pixel its motion.
//! Without a motion prepass there are no twins and nothing costs more.
//!
//! The Ultra path (`GrassContact`: Enhanced lighting, the Contact shadows
//! option, a motion prepass, which TAA and DLSS bring, and an area whose
//! flora file shapes its grass, `grass_blades`) draws the grass
//! as the solid surfaces are instead, as Toni Macaroni's grass is drawn: it
//! is alpha tested and opaque, so the patch itself writes its depth and its
//! motion in the prepass and needs no twin. The halo above cannot form,
//! since nothing is blended, and TAA smooths the cut edges. In the depth,
//! the grass casts contact shadows on the ground and on other grass, and it
//! takes them itself along the light the ground's take (`grass.wesl`).
//! Nothing blends, so a texel is kept with the chance its alpha (times the
//! fade) gives, by a dither that changes every frame, and TAA's average
//! of the frames gives back the blended look. It stays out of the sun's
//! shadow map, as on every other path.
//!
//! The Ultra path also lights the grass as the ground it grows on is lit
//! (`grass.wesl`). Where the room has no lightmap, the room's mesh is lit
//! by its own self-illumination and the area's lights meant for static
//! meshes, not by full light. Each tuft takes the self-illumination of the
//! room mesh drawn under it (`ground_light`), since the walkmesh it grows on
//! is often another mesh. Each blade darkens toward its root, takes a normal
//! bent up and out from its tuft's centre, passes on some of a light it is
//! seen against, and each tuft's colour turns a little by a hash of its
//! point.
//!
//! Near a doorway into another cell, the grass of the shown cell and that
//! of the other cell leave out the points that the camera does not see
//! there (`cut_at_doorways`, `game_render::doorway_view`).

// `SHADERS` checks the grass's shader for the look-dev build's spare
// slots while this crate compiles, and the shader is long.
#![allow(long_running_const_eval)]

use asset_odyssey::grass::Tuft;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, VisibilityRange};
use bevy::core_pipeline::prepass::MotionVectorPrepass;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::material_bind_groups::FallbackBuffer;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BlendComponent, BlendFactor,
    BlendOperation, BlendState, BufferBindingType, ColorWrites, CompareFunction, PipelineCache,
    PreparedBindGroup, RenderPipelineDescriptor, ShaderStages, ShaderType,
    SpecializedMeshPipelineError, UnpreparedBindingResource,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::shader::ShaderRef;
use console::{AnimationTime, DumpDue, DumpFacts};
use game_render::doorway_view::{Cuts, CutsItself, DoorwaysCut, DrawnWith};
use game_render::material::NO_CUT;

use bevy::mesh::{MeshVertexAttribute, VertexFormat};
use kjk_game::display::Display;
use kjk_game::grass_load::{FloraRedraw, FloraView, prepare};
#[cfg(feature = "probes")]
use kjk_game::probe_kit::{Checks, check, not_installed};
use kjk_game::scene::{
    self, ActiveScenes, CellMember, Culling, DormantCell, PrimaryScene, RenderCell,
};
use kjk_game::sky_now::{Reader, SkyNow, Suns};
use kjk_game::viewer::{LoadedScene, SceneGrass};

mod flora_cull;
mod flora_shadow;
mod hanging_debug;
mod hanging_strands;

/// Each vertex's share of the sway: 0 at the bottom edge, 1 at the top.
const SWAY: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassSway", 988_540_917, VertexFormat::Float32);
/// The cluster's point, the same on its four vertices: what its fade, sway
/// and drawing at all go by.
const BASE: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassBase", 988_540_918, VertexFormat::Float32x3);
/// The light of the ground under the cluster where the room has no
/// lightmap (`ground_light`), the same on its four vertices.
pub const GROUND: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassGround", 988_540_919, VertexFormat::Float32x3);
/// Per-vertex strand metadata `(touching, length_m, seed_phase, kind)` for
/// hanging strands (`hanging_strands`).
pub const STRAND_INFO: MeshVertexAttribute =
    MeshVertexAttribute::new("StrandInfo", 988_540_921, VertexFormat::Float32x4);

/// A room's grass mesh: the room's index in `LoadedScene::rooms`. Each also
/// carries the game's `scene::RoomPart`, which the room culling reads.
#[derive(Component)]
struct GrassOf(usize);
/// The grass's shader, which imports the game's `kjk::lighting`, and the
/// flora's cull (`flora_cull`).
pub const SHADERS: &[kjk_game::shader_checks::SystemShader] = &[
    kjk_game::system_shader!("grass.wesl"),
    kjk_game::system_shader!("flora_cull.wesl"),
];

/// Whole within this distance (metres), and swaying (EXE-NOTES
/// `GRASS_FADE`, `GRASS_WIND`).
pub const NEAR_M: f32 = 15.0;
/// Gone from this distance (`GRASS_DISTANCE_M`).
pub const FAR_M: f32 = 30.0;
/// `GrassParams::shape.w` flags.
const FOGGED: u32 = 1;
const LIGHTMAPPED: u32 = 2;
/// The area is drawn under the bake of Enhanced Lightmaps
/// (`LoadedScene::baked`). Its room lightmaps are stored at half their
/// level, and the rooms' shader doubles them (`BAKED_GAIN` in
/// `odyssey.wesl`). The grass's shader doubles its lightmap too, so that
/// grass is as bright as the ground it grows on.
const BAKED: u32 = 4;
/// The grass's lightmap holds linear HDR radiance (`.klm`), not gamma 2.2
/// half-gain stored values.
const LINEAR_LIGHTMAP: u32 = 8;
/// Unlightmapped patch lit per-tuft via `Mesh::ATTRIBUTE_COLOR` in linear HDR
/// radiance from `AreaProbes` (or room ambient fallback).
const VERTEX_LIT: u32 = 16;
/// The patch's lightmap is the new lightmap of its room's override under the
/// grass (`GrassPatch::ground_lightmap`), not its walkmesh's. Only the Ultra
/// path takes it; the other paths draw the patch as one with no lightmap.
const GROUND_LIGHTMAP: u32 = 32;
/// The shaped grass draws each plant kind in its flat colour (`FloraView`).
const FLAT_KINDS: u32 = 64;
/// The shaped grass draws each layer in the colour of its height
/// (`FloraView`).
const FLAT_LAYERS: u32 = 128;
/// Hanging strand or leaf material has an albedo texture (`art_texture`).
const HANG_ART: u32 = 256;
/// Hanging strand or leaf material has an OpenGL normal map (`relief_texture`).
const HANG_NORMAL: u32 = 512;
/// Hanging strand or leaf material has a roughness map (`leaf_maps_texture`).
const HANG_ROUGH: u32 = 1024;
/// `GrassMaterial::strand` modes: 0 = regular grass, 1 = hanging stem ribbons,
/// 2 = hanging 3D leaf clusters pulled from storage buffers.
pub const STRAND_MODE_STEM: u8 = 1;
pub const STRAND_MODE_LEAF: u8 = 2;
/// Hanging leaves that the cull (`flora_cull`) draws.
const STRAND_MODE_LEAF_CULLED: u8 = 3;
/// The patch is in a cell with a doorway in the picture, so it is cut at the
/// openings of `GrassMaterial::doorway`.
const CUT: u32 = 2048;
/// How far the bounds stand out round the tufts, in quad sizes, at the
/// least: a top edge 1.2 quads tall.
const REACH_QUADS: f32 = 1.2;
/// The sway's clock and the views, which every grass material reads, as
/// three numbers of four. The first: x is the clock's reading in seconds, y
/// its reading the frame before (the motion prepass's sway then), z 1 when
/// the main pass is linear, and w the frame of the Ultra path's dither,
/// from 0 to 63. The second: the scene camera's place (Bevy space), w 1
/// when there is one; the sun's shadow pass judges the plants' distance
/// from it. The third: the main character's chest, w the radius about the
/// line from the camera to it in which plants that fade for the character
/// fade (`CAMERA_FADE_M`), 0 without a character. Then the shaped grass's
/// world from its local space, this frame's and the last frame's, four
/// columns each: the scene root's transform, which `grass.wesl` takes in
/// place of Bevy's mesh transform, since its draws (`flora_cull`) number
/// their plants and not Bevy's meshes. One buffer for all of them, written
/// once a frame (`blow`), so no material changes as the grass sways.
pub const CLOCK: Handle<ShaderBuffer> = uuid_handle!("b7e2c1a4-3d59-4f86-9a0c-5e1d7f2b6c38");
/// The lists a patch without blade shapes binds in their place
/// (`GrassMaterial::shaped`): never read.
const NO_SHAPES: Handle<ShaderBuffer> = uuid_handle!("2f6c9e14-8b3a-4d57-a1e0-7c4b93d5e816");
/// The texture's alpha test (`grass.wesl`'s `ALPHA_TEST`).
const ALPHA_TEST: f32 = 0.4;

struct GrassPlugin;

/// The grass as a rendering system that a program hands to the game
/// (`kjk_game::systems`, docs/BUILD.md).
pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "grass",
    plugin: |app| {
        app.add_plugins(GrassPlugin);
    },
    shaders: SHADERS,
    // The grass is spawned from the area as loaded (`SceneGrass`).
    area_builders: &[],
    vertex_attributes: &[
        ("sway", SWAY),
        ("base", BASE),
        ("ground", GROUND),
        ("strand_info", STRAND_INFO),
    ],
    probes: PROBES,
};

/// The grass's probe groups in `kjk sim probes`.
#[cfg(feature = "probes")]
const PROBES: &[kjk_game::systems::ProbeGroup] = &[("grass culling", culling_probes)];
#[cfg(not(feature = "probes"))]
const PROBES: &[kjk_game::systems::ProbeGroup] = &[];

/// The kind of the warm-up's pairs for the grass's pipelines
/// (`warmup::WarmupMesh`): `grass 0` the patch, `grass 1` its motion twin
/// and `grass 2` the patch on the Ultra path (`GrassContact`), then the
/// mesh's shape.
const WARMUP_KIND: &str = "grass";

/// Grass pipelines warmed for a lightmapped patch: `grass <kind> 0`. The kind
/// is 0 for the plain pass, 1 with the motion vectors and 2 with the contact
/// shadows' depth.
const WARMUP_LIGHTMAPPED: &[&str] = &["grass 0 0", "grass 1 0", "grass 2 0"];
/// Grass pipelines warmed for a vertex-lit patch, whose mesh carries
/// `ATTRIBUTE_COLOR`: `grass <kind> 1`.
const WARMUP_VERTEX_LIT: &[&str] = &["grass 0 1", "grass 1 1", "grass 2 1"];

/// The lightning's flash (`weather::Flash`) into the grass's few
/// materials, when it changes, as the weather puts it into the area's
/// light list. Only a material whose flash differs is changed, because a
/// changed material is prepared again in the render world.
fn flash(flash: Res<game_render::weather::Flash>, mut grass: ResMut<Assets<GrassMaterial>>) {
    let (at, colour) = (flash.at.extend(flash.radius), flash.colour.extend(0.0));
    let stale: Vec<AssetId<GrassMaterial>> = grass
        .iter()
        .filter(|(_, material)| {
            material.params.flash_at != at || material.params.flash_colour != colour
        })
        .map(|(id, _)| id)
        .collect();
    for id in stale {
        if let Some(mut material) = grass.get_mut(id) {
            material.params.flash_at = at;
            material.params.flash_colour = colour;
        }
    }
}

/// How many grass materials are loaded, beside the other materials in the
/// dump's `assets` (`scene_view::AssetsCounted`).
fn count(grass: Res<Assets<GrassMaterial>>, facts: Option<ResMut<DumpFacts>>) {
    let Some(mut facts) = facts.filter(|facts| facts.wanted()) else {
        return;
    };
    if let Some(assets) = facts
        .0
        .get_mut("assets")
        .and_then(serde_json::Value::as_object_mut)
    {
        assets.insert("grass_materials".into(), grass.len().into());
    }
}

/// The material of a warm-up's stand-in for the pair `grass <kind> <vertex_lit>`
/// (or legacy `grass <kind>`): one for each combination, made once.
fn stand_in(words: &[&str], entity: Entity, world: &mut World) {
    let (kind, vertex_lit) = match words {
        [kind] | [kind, "0"] => (*kind, false),
        [kind, "1"] => (*kind, true),
        _ => return,
    };
    let (index, motion, contact) = match kind {
        "0" => (0, false, false),
        "1" => (1, true, false),
        "2" => (2, false, true),
        _ => return,
    };
    // Skip stale remembered `vertex_lit` pairs whose stand-in mesh lacks
    // `Mesh::ATTRIBUTE_COLOR` (older stores learned `grass _ 1` on lightmapped
    // patches that have no vertex colour attribute).
    if vertex_lit {
        let has_color = world
            .get::<Mesh3d>(entity)
            .and_then(|mesh| world.resource::<Assets<Mesh>>().get(&mesh.0))
            .is_some_and(|mesh| {
                mesh.try_attribute_option(Mesh::ATTRIBUTE_COLOR)
                    .ok()
                    .flatten()
                    .is_some()
            });
        if !has_color {
            return;
        }
    }
    let idx = index + usize::from(vertex_lit) * 3;
    let material = {
        let made = world.get_resource_or_init::<StandInMaterials>();
        made.0[idx].clone()
    };
    let material = match material {
        Some(material) => material,
        None => {
            let mut params = GrassParams::default();
            if vertex_lit {
                params.shape.w = VERTEX_LIT as f32;
            }
            let material = world
                .resource_mut::<Assets<GrassMaterial>>()
                .add(GrassMaterial {
                    params,
                    art: None,
                    lightmap: None,
                    clock: CLOCK,
                    probes: kjk_game::light_probes::AREA_PROBES,
                    lights: kjk_game::lights::AREA_LIGHTS,
                    doorway: NO_CUT,
                    motion,
                    contact,
                    shaped: None,
                    strand: 0,
                    relief: None,
                    leaf_maps: None,
                });
            world.resource_mut::<StandInMaterials>().0[idx] = Some(material.clone());
            material
        }
    };
    if let Ok(mut stand_in) = world.get_entity_mut(entity) {
        stand_in.insert(MeshMaterial3d(material));
    }
}

/// The warm-up's stand-ins' materials, across the kinds without and with
/// `vertex_lit`.
#[derive(Resource, Default)]
struct StandInMaterials([Option<Handle<GrassMaterial>>; 6]);

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &CLOCK,
                kjk_game::shader_data::buffer_of(&[Vec4::ZERO; CLOCK_VECS]),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &NO_SHAPES,
                kjk_game::shader_data::buffer_of(&[Vec4::ZERO; 16]),
            );
        game_render::warmup::register_stand_ins(app, WARMUP_KIND, 2, stand_in);
        game_render::extract_gates::gate_material::<GrassMaterial>(app);
        app.add_plugins((
            MaterialPlugin::<GrassMaterial>::default(),
            flora_shadow::FloraShadowPlugin,
            flora_cull::FloraCullPlugin,
        ))
        .init_resource::<GrassContact>()
        .init_resource::<FloraView>()
        .insert_resource(hanging_debug::initial_view())
        .add_systems(
            Update,
            game_render::vram_pressure::rebind_material::<GrassMaterial>
                .after(game_render::vram_pressure::rebind_replaced),
        )
        .add_systems(
            Update,
            // Before the warm-up, which reads the patches' meshes.
            // It also runs when the lighting changes between Classic
            // and Enhanced, and does nothing in other frames.
            (
                spawn,
                hanging_debug::sync_debug,
                hanging_strands::sync_strands,
            )
                .after(scene::SceneSpawn)
                .before(kjk_game::pipelines::WarmupStart),
        )
        .add_systems(
            Update,
            (
                option.before(show),
                show.after(scene::RoomsCulled),
                contact_mode.before(twins),
                flora_view,
                // After the spawn, whose despawn of the old area's patches
                // (and the scene's, of the whole area) is applied first, so a
                // twin is never put under a patch that is gone.
                twins.after(spawn),
                blow,
                count
                    .after(kjk_game::scene_view::AssetsCounted)
                    .before(console::ConsoleQueue),
                hanging_strands::count::log.run_if(flora_cull::log::on),
            ),
        )
        .add_systems(
            PostUpdate,
            flash
                .run_if(resource_exists_and_changed::<game_render::weather::Flash>)
                .after(game_render::weather::FlashLit)
                // Its materials' change goes to the render world in the
                // same frame as the area's own flash.
                .before(bevy::asset::AssetEventSystems),
        )
        .add_systems(
            PostUpdate,
            cut_at_doorways
                .in_set(kjk_game::crafts_around::CraftViews)
                .run_if(resource_exists::<Cuts>)
                .after(DoorwaysCut)
                .before(bevy::asset::AssetEventSystems),
        );
    }
}

/// The flora view's flags in `GrassParams::shape.w`.
fn view_flags(view: FloraView) -> u32 {
    match view {
        FloraView::Plants => 0,
        FloraView::Layers => FLAT_LAYERS,
        FloraView::Kinds => FLAT_KINDS,
    }
}

/// The view's flags put in every shaped patch's material when the view
/// changes or a patch is spawned.
fn flora_view(
    view: Res<FloraView>,
    added: Query<(), Added<GrassShaped>>,
    patches: Query<&MeshMaterial3d<GrassMaterial>, With<GrassShaped>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
) {
    if !view.is_changed() && added.is_empty() {
        return;
    }
    let wanted = view_flags(*view);
    for material in &patches {
        let Some(flags) = materials
            .get(&material.0)
            .map(|material| material.params.shape.w as u32)
        else {
            continue;
        };
        let flags_now = (flags & !(FLAT_KINDS | FLAT_LAYERS)) | wanted;
        if flags_now != flags
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.params.shape.w = flags_now as f32;
        }
    }
}

/// A room's shaped grass (`grass_blades`), drawn in place of its patch on
/// the Ultra path.
#[derive(Component)]
pub struct GrassShaped;

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct GrassParams {
    pub ambient: Vec4,
    pub diffuse: Vec4,
    pub emissive: Vec4,
    pub fog_color: Vec4,
    pub fog_range: Vec4,
    /// x: quad size, y: far radius² (900: 30 m), z: near radius² (225:
    /// 15 m), w: flags (1 = fogged, 2 = lightmap).
    pub shape: Vec4,
    /// xy: the area's wind direction × strength (`WindPower` 0, 1, 2 along
    /// +X+Y, game space). z and w: the area's gusts (`area_wind::of_plants`).
    /// The sway's clock is `CLOCK`.
    pub wind: Vec4,
    /// The lightning's light (`weather::Flash`): xyz where (Bevy world
    /// space), w its radius (0: none).
    pub flash_at: Vec4,
    /// Its colour: its keyed colour × its multiplier, added to the stored
    /// (gamma-encoded) values the shader works on.
    pub flash_colour: Vec4,
    /// xyz: the room's origin (game space), from which the Ultra path
    /// judges which of the area's lights reach the patch, as the room's own
    /// meshes do.
    pub origin: Vec4,
    /// The hanging plants' colours and brightness. Grass does not read them.
    pub hang: kjk_game::shading_file::HangLook,
}

#[derive(Asset, TypePath, Clone, Debug)]
pub struct GrassMaterial {
    pub params: GrassParams,
    pub art: Option<Handle<Image>>,
    pub lightmap: Option<Handle<Image>>,
    /// The sway's clock (`CLOCK`).
    pub clock: Handle<ShaderBuffer>,
    /// The area's probe list (`light_probes::AREA_PROBES`), for the sun the
    /// ground's contact shadows follow.
    pub probes: Handle<ShaderBuffer>,
    /// The area's lights (`material::AREA_LIGHTS`), which light the Ultra
    /// path's grass as they light a room's mesh with no lightmap.
    pub lights: Handle<ShaderBuffer>,
    /// The openings that the grass is cut at near a doorway (`CUT`). It has
    /// the number of the main material's binding, because
    /// `odyssey_bindings.wesl` declares it for both.
    pub doorway: Handle<ShaderBuffer>,
    /// A motion twin's (see the module docs): drawn in the prepass alone.
    pub motion: bool,
    /// Drawn on the Ultra path (`GrassContact`).
    pub contact: bool,
    /// A shaped patch's tuft list and shape list (`grass_blades`), which
    /// its vertices are pulled from.
    pub shaped: Option<(Handle<ShaderBuffer>, Handle<ShaderBuffer>)>,
    /// Drawn as hanging plant stems (`1`) or hanging leaf clusters (`2`).
    pub strand: u8,
    /// The relief of a shaped patch's leaves (`grass_blades::Shapes::relief`).
    pub relief: Option<Handle<Image>>,
    /// The maps of a shaped patch's leaves (`grass_blades::Shapes::maps`).
    pub leaf_maps: Option<Handle<Image>>,
}

/// `GrassMaterial`'s bindings as Bevy makes them. With ray queries
/// available, the material adds the bounce light's probe volume
/// (`rt_gi::RtGiResources::volume`) at `DDGI_BINDING`, which is a buffer of
/// the render world that no handle names (`as_bind_group`).
#[derive(AsBindGroup)]
pub struct GrassBound {
    #[uniform(0)]
    params: GrassParams,
    #[texture(1)]
    #[sampler(2)]
    art: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    lightmap: Option<Handle<Image>>,
    #[storage(5, read_only)]
    clock: Handle<ShaderBuffer>,
    #[storage(6, read_only)]
    probes: Handle<ShaderBuffer>,
    #[storage(7, read_only)]
    lights: Handle<ShaderBuffer>,
    #[storage(9, read_only)]
    tuft_list: Handle<ShaderBuffer>,
    #[storage(10, read_only)]
    shape_list: Handle<ShaderBuffer>,
    /// The weather's fog now (`rain::RAIN_MAP_PARAMS`), which the Ultra
    /// path fogs the grass with, as the rooms are fogged.
    #[storage(11, read_only)]
    rain_map_params: Handle<ShaderBuffer>,
    /// The relief of the leaves (`GrassMaterial::relief`), sampled with the
    /// picture's sampler. Without one the binding holds Bevy's blank image,
    /// which the shader does not read.
    #[texture(12)]
    relief: Option<Handle<Image>>,
    /// The maps of the leaves (`GrassMaterial::leaf_maps`), sampled as the
    /// relief is; Bevy's blank image without them, which the shader does
    /// not read.
    #[texture(13)]
    leaf_maps: Option<Handle<Image>>,
    /// The shade of the clouds (`kjk_game::cloud_shade`), which only the
    /// shaders of an area with clouds read.
    #[texture(15, visibility(fragment))]
    #[sampler(16, visibility(fragment))]
    cloud_shade: Handle<Image>,
    /// The openings of `GrassMaterial::doorway`. Only the fragment stage
    /// reads them.
    #[storage(45, read_only, visibility(fragment))]
    doorway: Handle<ShaderBuffer>,
}

/// The binding of the bounce light's probe volume (`grass.wesl`'s `ddgi`).
const DDGI_BINDING: u32 = 8;
/// The binding of the suns' traced reach (`grass.wesl`'s `traced`).
const TRACED_BINDING: u32 = 14;

impl GrassMaterial {
    fn bound(&self) -> GrassBound {
        GrassBound {
            params: self.params,
            art: self.art.clone(),
            lightmap: self.lightmap.clone(),
            clock: self.clock.clone(),
            probes: self.probes.clone(),
            lights: self.lights.clone(),
            tuft_list: self.shaped.as_ref().map_or(NO_SHAPES, |s| s.0.clone()),
            shape_list: self.shaped.as_ref().map_or(NO_SHAPES, |s| s.1.clone()),
            rain_map_params: game_render::rain::RAIN_MAP_PARAMS,
            relief: self.relief.clone(),
            leaf_maps: self.leaf_maps.clone(),
            cloud_shade: kjk_game::cloud_shade::CLOUD_SHADE,
            doorway: self.doorway.clone(),
        }
    }
}

impl AsBindGroup for GrassMaterial {
    type Data = GrassKey;
    type Param = (
        <GrassBound as AsBindGroup>::Param,
        Option<SRes<game_render::rt_gi::RtGiResources>>,
        Option<SRes<game_render::rt_direct::RtDirectResources>>,
    );

    fn label() -> &'static str {
        "GrassMaterial"
    }

    fn bind_group_data(&self) -> GrassKey {
        self.into()
    }

    fn build_bind_group(
        &self,
        layout: &BindGroupLayout,
        device: &RenderDevice,
        param: &mut SystemParamItem<'_, '_, Self::Param>,
        force_no_bindless: bool,
        output: &mut BindGroupBuilder,
    ) -> Result<(), AsBindGroupError> {
        if kjk_game::render_options::available() {
            return Err(AsBindGroupError::CreateBindGroupDirectly);
        }
        self.bound()
            .build_bind_group(layout, device, &mut param.0, force_no_bindless, output)
    }

    fn as_bind_group(
        &self,
        layout_descriptor: &BindGroupLayoutDescriptor,
        device: &RenderDevice,
        cache: &PipelineCache,
        fallback_buffer: &FallbackBuffer,
        shader_buffers: &RenderAssets<GpuShaderBuffer>,
        param: &mut SystemParamItem<'_, '_, Self::Param>,
    ) -> Result<PreparedBindGroup, AsBindGroupError> {
        let layout = cache.get_bind_group_layout(layout_descriptor);
        let mut builder = BindGroupBuilder::default();
        self.bound()
            .build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        let waiting = builder.binding_resources.iter().any(|(_, binding)| {
            matches!(binding, UnpreparedBindingResource::ShaderBuffer(handle)
                if shader_buffers.get(handle.id()).is_none())
        });
        if waiting {
            return Err(AsBindGroupError::RetryNextUpdate);
        }
        let mut entries: Vec<BindGroupEntry> = builder
            .binding_resources
            .iter()
            .map(|(index, binding)| BindGroupEntry {
                binding: *index,
                resource: binding.get_binding(fallback_buffer, shader_buffers),
            })
            .collect();
        if kjk_game::render_options::available() {
            let (Some(rt_gi), Some(rt_direct)) = (param.1.as_ref(), param.2.as_ref()) else {
                return Err(AsBindGroupError::RetryNextUpdate);
            };
            entries.push(BindGroupEntry {
                binding: DDGI_BINDING,
                resource: rt_gi.volume().as_entire_binding(),
            });
            entries.push(BindGroupEntry {
                binding: TRACED_BINDING,
                resource: rt_direct.output().as_entire_binding(),
            });
        }
        let bind_group = device.create_bind_group(Self::label(), &layout, &entries);
        drop(entries);
        Ok(PreparedBindGroup {
            bindings: game_render::material::owned_bindings(builder, shader_buffers),
            bind_group,
        })
    }

    fn bind_group_layout_entries(
        device: &RenderDevice,
        force_no_bindless: bool,
    ) -> Vec<BindGroupLayoutEntry> {
        let mut entries = GrassBound::bind_group_layout_entries(device, force_no_bindless);
        if kjk_game::render_options::available() {
            entries.extend(
                [DDGI_BINDING, TRACED_BINDING].map(|binding| BindGroupLayoutEntry {
                    binding,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }),
            );
        }
        entries
    }
}

impl game_render::vram_pressure::SamplesImages for GrassMaterial {
    fn samples_any(&self, ids: &[AssetId<Image>]) -> bool {
        [&self.art, &self.lightmap]
            .into_iter()
            .flatten()
            .any(|image| ids.contains(&image.id()))
    }
}

/// What the pipeline differs by: the twin's vs the patch's, and whether the
/// patch carries per-tuft linear probe colors.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct GrassKey {
    motion: bool,
    vertex_lit: bool,
    contact: bool,
    shaped: bool,
    strand: u8,
    /// Clouds shade the land (`CLOUD_SHADE`).
    cloud_shade: bool,
}

impl From<&GrassMaterial> for GrassKey {
    fn from(material: &GrassMaterial) -> GrassKey {
        GrassKey {
            motion: material.motion,
            vertex_lit: (material.params.shape.w as u32 & VERTEX_LIT) != 0,
            contact: material.contact,
            shaped: material.shaped.is_some() && material.strand == 0,
            strand: material.strand,
            cloud_shade: kjk_game::light_mode::cloud_shade_in_shaders(),
        }
    }
}

/// A patch's motion twin, a child of its patch.
#[derive(Component)]
pub struct GrassMotion;

impl Material for GrassMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    /// A twin is alpha masked: Bevy's prepass leaves blended surfaces out.
    fn alpha_mode(&self) -> AlphaMode {
        if self.motion || self.contact {
            AlphaMode::Mask(ALPHA_TEST)
        } else {
            AlphaMode::Blend
        }
    }

    /// Drawn before everything truly see-through, as the blended opaque
    /// surfaces are (`material::OPAQUE_FIRST`), and after all of them, as
    /// KOTOR draws its grass after its meshes (`OdysseyMaterial::rank`): it
    /// writes depth, so what is see-through and behind it stays hidden and
    /// what is in front shows.
    /// Sorted by the middle of its patch, nearer than a saber's blade in the
    /// grass, it drew over the blade (issue 193).
    fn depth_bias(&self) -> f32 {
        game_render::material::GRASS_AFTER_MESHES
    }

    /// Only the twins reach it: Bevy's prepass leaves the blended patches
    /// out.
    fn enable_prepass() -> bool {
        true
    }

    fn prepass_vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn prepass_fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    /// Only the flora's layers that cast (`flora_shadow`) reach the sun's
    /// shadow pass: every other patch is `NotShadowCaster`.
    fn enable_shadows() -> bool {
        true
    }

    /// `GRASS_BLEND`: blended by the source alpha, depth writes on, culling
    /// off; the alpha test is the shader's. A twin draws nothing in the
    /// main pass.
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let prepass = descriptor
            .vertex
            .shader_defs
            .contains(&"PREPASS_PIPELINE".into());
        let shaped = key.bind_group_data.shaped;
        let strand = key.bind_group_data.strand;
        // The sun's shadow pass (`flora_shadow`): Bevy draws a directional
        // light's shadow with an orthographic, unclipped depth key, which a
        // camera's prepass never has.
        if prepass
            && shaped
            && key
                .mesh_key
                .contains(bevy::pbr::MeshPipelineKey::UNCLIPPED_DEPTH_ORTHO)
        {
            descriptor.vertex.shader_defs.push("GRASS_SHADOW".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_SHADOW".into());
            }
        }
        let mut attrs = if strand == STRAND_MODE_STEM {
            for defs in [
                Some(&mut descriptor.vertex.shader_defs),
                descriptor.fragment.as_mut().map(|f| &mut f.shader_defs),
            ]
            .into_iter()
            .flatten()
            {
                defs.push("GRASS_STRAND".into());
            }
            vec![
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
                Mesh::ATTRIBUTE_TANGENT.at_shader_location(2),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(3),
                Mesh::ATTRIBUTE_UV_1.at_shader_location(4),
                Mesh::ATTRIBUTE_COLOR.at_shader_location(5),
                STRAND_INFO.at_shader_location(6),
            ]
        } else if strand == STRAND_MODE_LEAF || strand == STRAND_MODE_LEAF_CULLED {
            for defs in [
                Some(&mut descriptor.vertex.shader_defs),
                descriptor.fragment.as_mut().map(|f| &mut f.shader_defs),
            ]
            .into_iter()
            .flatten()
            {
                defs.push("GRASS_HANG_LEAF".into());
                if strand == STRAND_MODE_LEAF_CULLED {
                    defs.push("HANG_CULLED".into());
                }
            }
            vec![kjk_game::grass_blades::SLOT.at_shader_location(0)]
        } else if shaped {
            // A shaped patch's vertices are pulled from its lists.
            for defs in [
                Some(&mut descriptor.vertex.shader_defs),
                descriptor.fragment.as_mut().map(|f| &mut f.shader_defs),
            ]
            .into_iter()
            .flatten()
            {
                defs.push("GRASS_SHAPED".into());
            }
            vec![kjk_game::grass_blades::SLOT.at_shader_location(0)]
        } else {
            vec![
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
                Mesh::ATTRIBUTE_UV_1.at_shader_location(2),
                SWAY.at_shader_location(3),
                BASE.at_shader_location(4),
            ]
        };
        if key.bind_group_data.cloud_shade
            && let Some(fragment) = descriptor.fragment.as_mut()
        {
            fragment.shader_defs.push("CLOUD_SHADE".into());
        }
        // A warm-up stand-in remembered from before the attribute has none.
        if shaped {
            descriptor.vertex.shader_defs.push("GRASS_GROUND".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_GROUND".into());
            }
        } else if strand == 0 && layout.0.contains(GROUND) {
            attrs.push(GROUND.at_shader_location(6));
            descriptor.vertex.shader_defs.push("GRASS_GROUND".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_GROUND".into());
            }
        }
        if key.bind_group_data.vertex_lit && strand == 0 {
            if !shaped {
                attrs.push(Mesh::ATTRIBUTE_COLOR.at_shader_location(5));
            }
            descriptor
                .vertex
                .shader_defs
                .push("GRASS_VERTEX_LIT".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_VERTEX_LIT".into());
            }
        }
        if key.bind_group_data.contact {
            descriptor.vertex.shader_defs.push("GRASS_CONTACT".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_CONTACT".into());
                if !prepass && kjk_game::render_options::available() {
                    fragment.shader_defs.push("GRASS_BOUNCE".into());
                }
            }
        }
        // The module with the openings has them behind this switch.
        descriptor.vertex.shader_defs.push("DOORWAY".into());
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.push("DOORWAY".into());
        }
        descriptor.vertex.buffers = if shaped || strand == STRAND_MODE_LEAF_CULLED {
            // A shaped patch's plants come from the cull's lists, one entry
            // a plant (`flora_cull::DrawFloraLists`).
            let _ = layout.0.get_layout(&attrs)?;
            vec![bevy::mesh::VertexBufferLayout {
                array_stride: 4,
                step_mode: bevy::render::render_resource::VertexStepMode::Instance,
                attributes: vec![bevy::render::render_resource::VertexAttribute {
                    format: VertexFormat::Uint32,
                    offset: 0,
                    shader_location: 0,
                }],
            }]
        } else {
            vec![layout.0.get_layout(&attrs)?]
        };
        descriptor.primitive.cull_mode = None;
        let hidden = key.bind_group_data.motion && !prepass;
        if !prepass {
            // The main pass's shader has two (the prepass's one).
            let entry = if hidden { "hidden" } else { "vertex" };
            descriptor.vertex.entry_point = Some(entry.into());
        }
        // On the Ultra path the prepass of the flora and of the hanging
        // plants has already chosen every plant pixel: the alpha test and
        // the fade's dither, and its depth. So a view with a depth prepass
        // draws their main pass on that depth (`Equal`), with no alpha test and no discard
        // (`GRASS_DEPTH_EQUAL`). The GPU then shades only the pixels the
        // prepass kept, and Apple's hidden-surface removal works in that
        // pass. Both passes work out the position with the same math, and
        // it is `@invariant`, so the two depths are the same to the bit.
        let depth_equal = (shaped || strand != 0)
            && !prepass
            && !hidden
            && key.bind_group_data.contact
            // A motion prepass draws every alpha-tested plant into the
            // depth prepass (`prepasses::keep_coverage`). In the frame a
            // view loses it, its prepass may hold no flora.
            && key.mesh_key.contains(
                bevy::pbr::MeshPipelineKey::DEPTH_PREPASS
                    | bevy::pbr::MeshPipelineKey::MOTION_VECTOR_PREPASS,
            )
            && kjk_game::render_options::overdraw_debug() == 0;
        if depth_equal && let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.push("GRASS_DEPTH_EQUAL".into());
        }
        if let Some(fragment) = descriptor.fragment.as_mut()
            && !prepass
        {
            let overdraw = !hidden && kjk_game::render_options::overdraw_debug() != 0;
            let blend = if overdraw {
                fragment.shader_defs.push("OVERDRAW_DEBUG".into());
                fragment.shader_defs.push(bevy::shader::ShaderDefVal::UInt(
                    "OVERDRAW_SCALE".into(),
                    kjk_game::render_options::overdraw_scale(),
                ));
                BlendState {
                    color: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                    alpha: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::Zero,
                        operation: BlendOperation::Add,
                    },
                }
            } else if key.bind_group_data.contact {
                BlendState::REPLACE
            } else {
                BlendState::ALPHA_BLENDING
            };
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = Some(blend);
                if hidden {
                    target.write_mask = ColorWrites::empty();
                }
            }
        }
        // The grass writes no normal into a normal prepass (ambient
        // occlusion's): the blades there keep the normal of what is behind
        // them. Beside the motion it marks its pixels in the alpha
        // (`is_plant` in `rt_direct.wesl`).
        if let Some(fragment) = descriptor.fragment.as_mut()
            && prepass
            && fragment.shader_defs.contains(&"NORMAL_PREPASS".into())
            && let Some(Some(normal)) = fragment.targets.first_mut()
        {
            let marks = (fragment.shader_defs).contains(&"MOTION_VECTOR_PREPASS".into());
            normal.write_mask = if marks {
                ColorWrites::ALPHA
            } else {
                ColorWrites::empty()
            };
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(if prepass {
                key.bind_group_data.contact
            } else {
                !hidden && !depth_equal
            });
            if depth_equal {
                depth.depth_compare = Some(CompareFunction::Equal);
            }
        }
        Ok(())
    }
}

/// The patch's quads in game space (`GRASS_SHAPE`): with `d` the tuft's
/// turn, the bottom edge `quad` wide on its point, the top edge `quad ×
/// size` wide and as high; a quarter of the texture each (the variant's:
/// u from 0.5 when odd, v from 0.5 from the third), its v rising up the
/// quad as the game's do (the other way round stands the tufts on their
/// heads: flowers at the ground).
fn patch_mesh(tufts: &[Tuft], ground: &[[f32; 3]], colors: Option<&[[f32; 4]]>, quad: f32) -> Mesh {
    let mut positions = Vec::with_capacity(tufts.len() * 4);
    let mut uvs = Vec::with_capacity(tufts.len() * 4);
    let mut indices = Vec::with_capacity(tufts.len() * 6);
    for (index, tuft) in tufts.iter().enumerate() {
        let p = Vec3::from_array(tuft.position);
        let d = Vec3::new(tuft.yaw.cos(), tuft.yaw.sin(), 0.0);
        let (bottom, top) = (quad / 2.0, quad * tuft.size / 2.0);
        let rise = Vec3::Z * quad * tuft.size;
        positions.extend(
            [
                p - d * bottom,
                p + d * bottom,
                p - d * top + rise,
                p + d * top + rise,
            ]
            .map(|corner| corner.to_array()),
        );
        let u = if tuft.variant % 2 == 1 { 0.5 } else { 0.0 };
        let v = if tuft.variant >= 2 { 0.5 } else { 0.0 };
        uvs.extend([[u, v], [u + 0.5, v], [u, v + 0.5], [u + 0.5, v + 0.5]]);
        let first = index as u32 * 4;
        indices.extend([0, 1, 2, 1, 3, 2].map(|corner| first + corner));
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_1,
        tufts
            .iter()
            .flat_map(|tuft| [tuft.lightmap_uv; 4])
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        SWAY,
        tufts
            .iter()
            .flat_map(|_| [0.0f32, 0.0, 1.0, 1.0])
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        BASE,
        tufts
            .iter()
            .flat_map(|tuft| [tuft.position; 4])
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        GROUND,
        (0..tufts.len())
            .flat_map(|i| [ground.get(i).copied().unwrap_or([1.0; 3]); 4])
            .collect::<Vec<_>>(),
    )
    .with_inserted_indices(Indices::U32(indices));
    if let Some(colors) = colors {
        mesh = mesh.with_inserted_attribute(
            Mesh::ATTRIBUTE_COLOR,
            colors.iter().flat_map(|c| [*c; 4]).collect::<Vec<_>>(),
        );
    }
    mesh
}

/// The way the room's light around a tuft at `at` (game space) mostly
/// comes from, packed for the leaves' sheen (`grass_blades::light_way_bits`):
/// its probes' six sides (Bevy's axes) weighed against each other. Its
/// length is how much brighter the brightest side is than the mean, so a
/// tuft lit evenly from all sides gets a short way and little sheen from
/// it. Zero where no probe is near.
fn probe_light_way(loaded: &LoadedScene, room: usize, at: [f32; 3]) -> u32 {
    let probe_pos = Vec3::from_array(at) + Vec3::Z * 0.6;
    let Some(sample) = loaded
        .probes
        .rooms
        .get(room)
        .and_then(|rp| rp.blend(probe_pos))
    else {
        return kjk_game::grass_blades::light_way_bits([0.0; 3]);
    };
    let level: Vec<f32> = sample
        .light
        .iter()
        .map(|side| side.dot(Vec3::new(0.299, 0.587, 0.114)).max(0.0))
        .collect();
    let way = Vec3::new(
        level[0] - level[1],
        level[2] - level[3],
        level[4] - level[5],
    );
    let mean = level.iter().sum::<f32>() / 6.0;
    if mean <= 1e-4 || way.length_squared() <= 1e-10 {
        return kjk_game::grass_blades::light_way_bits([0.0; 3]);
    }
    let share = (way.length() / (2.0 * mean)).clamp(0.0, 1.0);
    kjk_game::grass_blades::light_way_bits((way.normalize() * share).to_array())
}

/// Whether the suns differ enough from `held`, which the tufts' colours were
/// worked out with, for the tufts to be made again.
fn tufts_need(held: &Suns, now: &Suns) -> bool {
    [(held.first, now.first), (held.second, now.second)]
        .iter()
        .any(|(held, now)| {
            kjk_game::sky_now::has_moved(held.map(|s| s.way), now.map(|s| s.way), 2.0)
                || held.map(|s| s.colour) != now.map(|s| s.colour)
        })
}

/// Linear HDR irradiance for a tuft in a room without a lightmap, sampled from
/// `AreaProbes` (or room ambient fallback when no probe is near).
fn unlightmapped_tuft_color(
    (loaded, suns): (&LoadedScene, &Suns),
    room: usize,
    at: [f32; 3],
) -> [f32; 4] {
    let probe_pos = Vec3::from_array(at) + Vec3::Z * 0.6;
    let sample = loaded.probes.rooms.get(room).and_then(|rp| {
        rp.blend(probe_pos).or_else(|| {
            let mut best: Option<(f32, usize)> = None;
            for (idx, p) in rp.probes.iter().enumerate() {
                if !p.lit {
                    continue;
                }
                let across = p.at.truncate().distance(probe_pos.truncate());
                let dz = (p.at.z - probe_pos.z).abs();
                if across < 4.0 && dz < 2.5 {
                    let d2 = across * across + dz * dz;
                    if best.is_none_or(|(bd2, _)| d2 < bd2) {
                        best = Some((d2, idx));
                    }
                }
            }
            best.map(|(_, idx)| {
                let p = &rp.probes[idx];
                kjk_game::light_probes::ProbeSample {
                    light: p.light,
                    direct_scale: p.direct_scale,
                    sun: p.sun,
                    sun2: p.sun2,
                    hybrid: rp.hybrid,
                    rescued: rp.rescued,
                }
            })
        })
    });
    let irr = match sample {
        Some(sample) if sample.hybrid => {
            let indirect = sample.light[2] * 0.6
                + (sample.light[0] + sample.light[1] + sample.light[4] + sample.light[5]) * 0.1;
            let mut sun_direct = Vec3::ZERO;
            for (sun, share) in [(suns.first, sample.sun), (suns.second, sample.sun2)] {
                if let Some(sun) = sun {
                    sun_direct += sun.colour * (share * sun.way.y.max(0.0));
                }
            }
            indirect + sun_direct
        }
        Some(sample) => {
            let gain = if loaded.baked {
                kjk_game::stored_fill::GAIN
            } else {
                1.0
            };
            let lit = (sample.light[2] * gain).max(Vec3::ZERO);
            Vec3::new(lit.x.powf(2.2), lit.y.powf(2.2), lit.z.powf(2.2))
        }
        None => {
            let a = Vec3::from_array(loaded.ambient).max(Vec3::ZERO);
            Vec3::new(a.x.powf(2.2), a.y.powf(2.2), a.z.powf(2.2))
        }
    };
    [irr.x, irr.y, irr.z, 1.0]
}

/// The tufts' points grown on every side by a top edge's height, or by how
/// far the wind pushes a top edge aside (`wind` quads at most) and a little.
fn bounds(tufts: &[Tuft], quad: f32, wind: f32) -> Aabb {
    let points = tufts.iter().map(|tuft| Vec3::from_array(tuft.position));
    let (low, high) = points.fold((Vec3::MAX, Vec3::MIN), |(low, high), point| {
        (low.min(point), high.max(point))
    });
    let reach = Vec3::splat(quad * REACH_QUADS.max(wind + 0.2));
    Aabb::from_min_max(low - reach, high + reach)
}

/// The area's parameters for a patch, its lightmap's flag set when it has
/// one.
fn params(
    grass: &SceneGrass,
    scene: &LoadedScene,
    lightmapped: bool,
    ground_lightmap: bool,
    linear_lightmap: bool,
    vertex_lit: bool,
    origin: [f32; 3],
) -> GrassParams {
    let colour = |rgb: Vec3| rgb.extend(1.0);
    let mut flags = 0;
    if scene.fog.is_some() {
        flags |= FOGGED;
    }
    if lightmapped {
        flags |= LIGHTMAPPED;
    }
    if ground_lightmap {
        flags |= GROUND_LIGHTMAP;
    }
    if scene.baked {
        flags |= BAKED;
    }
    if linear_lightmap {
        flags |= LINEAR_LIGHTMAP;
    }
    if vertex_lit {
        flags |= VERTEX_LIT;
    }
    GrassParams {
        ambient: colour(grass.ambient),
        diffuse: colour(grass.diffuse),
        emissive: colour(grass.emissive),
        fog_color: scene
            .fog
            .map_or(Vec4::ZERO, |fog| colour(Vec3::from_array(fog.color))),
        fog_range: scene
            .fog
            .map_or(Vec4::ZERO, |fog| Vec4::new(fog.near, fog.far, 0.0, 0.0)),
        shape: Vec4::new(
            grass.quad_size,
            FAR_M * FAR_M,
            NEAR_M * NEAR_M,
            flags as f32,
        ),
        wind: kjk_game::area_wind::of_plants(scene),
        flash_at: Vec4::ZERO,
        flash_colour: Vec4::ZERO,
        origin: Vec3::from_array(origin).extend(1.0),
        hang: kjk_game::shading_file::HangLook::default(),
    }
}

/// The side (metres) of the squares Enhanced lighting cuts each room's
/// grass into (`chunk_side`).
const CHUNK_M: f32 = 16.0;

/// The side of the squares the grass is cut into under Enhanced lighting,
/// or `None` when it is not cut. `KJK_GRASS_CHUNKS=off` turns the cutting
/// off, and a number of metres (`KJK_GRASS_CHUNKS=24`) sets the side.
fn chunk_side() -> Option<f32> {
    static SIDE: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *SIDE.get_or_init(|| {
        let metres = std::env::var("KJK_GRASS_CHUNKS").ok();
        kjk_game::render_options::env_enabled("KJK_GRASS_CHUNKS").then(|| {
            metres
                .and_then(|metres| metres.trim().parse().ok())
                .unwrap_or(CHUNK_M)
                .max(1.0)
        })
    })
}

/// Whether Enhanced lighting draws the grass texture with mip levels whose
/// alpha is scaled up to keep the first level's coverage at the alpha test
/// (`TextureIr::rescale_alpha_mips_for_coverage`). `KJK_GRASS_MIPS=off`
/// turns it off.
fn coverage_mips() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| kjk_game::render_options::env_enabled("KJK_GRASS_MIPS"))
}

/// The grass texture as a lighting mode draws it. Classic lighting draws the
/// stock texture. Enhanced lighting draws it with its mip levels' alpha
/// scaled up (`coverage_mips`), so far blades stay as thick as near ones.
/// A texture whose encoding cannot be rescaled (DXT1) is drawn as stored.
fn grass_art(art: &asset_odyssey::texture::TextureIr, enhanced: bool) -> Image {
    if !(enhanced && coverage_mips() && art.can_rescale_alpha_mips()) {
        return scene::image(art);
    }
    scene::image(&kjk_game::scene::rescaled_cutout_ir(art, ALPHA_TEST))
}

/// `tufts` cut into the squares of a grid `side` metres wide over the
/// game's ground plane (its X and Y). Each list holds the indices of the
/// tufts in one square, the squares in the order of their grid position.
/// Every tuft is in exactly one list.
fn chunks(tufts: &[Tuft], side: f32) -> Vec<Vec<usize>> {
    let mut squares = std::collections::BTreeMap::<(i32, i32), Vec<usize>>::new();
    for (index, tuft) in tufts.iter().enumerate() {
        squares
            .entry(square_of(tuft, side))
            .or_default()
            .push(index);
    }
    squares.into_values().collect()
}

/// The grid position of the square `side` metres wide that holds `tuft`.
fn square_of(tuft: &Tuft, side: f32) -> (i32, i32) {
    let [x, y, _] = tuft.position;
    ((x / side).floor() as i32, (y / side).floor() as i32)
}

/// How far a camera can be from the middle of a chunk's box before none of
/// its plants is within `far`, where the shader has faded them out. A
/// chunk farther away than that is not drawn (`VisibilityRange`), which
/// leaves the picture as it was.
fn chunk_range(bounds: &Aabb, far: f32) -> VisibilityRange {
    let end = far + Vec3::from(bounds.half_extents).length();
    VisibilityRange {
        start_margin: 0.0..0.0,
        end_margin: end..end,
        use_aabb: true,
    }
}

/// The grass under each resident cell's root (`ActiveScenes`): under Classic
/// lighting one entity per room patch, and under Enhanced lighting one per
/// square of each patch (`chunks`). A change between the two lighting kinds
/// spawns the grass again, with the texture that kind draws (`grass_art`). An
/// area's shaped grass (`grass_blades`) is one entity per patch and per
/// kind of layer, those that cast shadows and those that do not.
#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    scenes: Option<Res<ActiveScenes>>,
    culling: Res<Culling>,
    display: Option<Res<Display>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    old: Query<(Entity, Option<&CellMember>), With<GrassOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    contact: Res<GrassContact>,
    redraw: Res<FloraRedraw>,
    mut generation: ResMut<flora_cull::FloraCullGeneration>,
    (sky, mut lit_for): (Res<SkyNow>, Local<Option<Suns>>),
    mut spawned_cells: Local<std::collections::BTreeMap<RenderCell, (Entity, bool)>>,
) {
    let Some(scenes) = scenes else {
        if !spawned_cells.is_empty() {
            spawned_cells.clear();
            for (patch, _) in &old {
                commands.entity(patch).try_despawn();
            }
        }
        return;
    };
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    let suns = sky.suns(Reader::Grass);
    // The tufts lit by the suns are made again when a sun moved. The flora
    // is, when a perf job or kjk Studio asks.
    let sun_moved = lit_for.as_ref().is_some_and(|held| tufts_need(held, &suns));
    if redraw.is_changed() || sun_moved {
        spawned_cells.clear();
    }
    spawned_cells.retain(|cell, _| scenes.contains(*cell));

    let side = chunk_side().filter(|_| enhanced);
    let grass_on = display.is_none_or(|display| display.grass);

    for (&cell, entry) in scenes.iter() {
        let Some(root) = entry.root else {
            continue;
        };
        // A hidden cell comes into the world in parts over many frames. Its
        // root has an id from the first part on, and may be there only
        // later (`game_render::parted_spawn`).
        if matches!(entry.state, scene::CellRenderState::PendingSpawn { .. }) {
            continue;
        }
        if spawned_cells.get(&cell) == Some(&(root, enhanced)) {
            continue;
        }
        // Despawn any prior grass patches belonging to this cell (e.g. LightingMode toggle).
        for (patch, member) in &old {
            if member.is_none_or(|m| m.0 == cell) {
                commands.entity(patch).try_despawn();
            }
        }
        spawned_cells.insert(cell, (root, enhanced));
        generation.0[flora_cull::GROUND] += 1;
        let is_active = entry.state == scene::CellRenderState::Active;
        if is_active {
            *lit_for = None;
        }

        let loaded = &entry.scene;
        let Some(grass) = &loaded.grass else {
            continue;
        };
        if game_render::spawn::hidden_for_test(&grass.texture) {
            continue;
        }
        // A texture that did not decode draws nothing rather than white quads.
        let Some(art) = loaded.textures.get(&grass.texture) else {
            continue;
        };
        let flora = grass.flora.as_ref();
        // The plants' shapes and kinds come ready when the flora was placed
        // in the background (`prepare`).
        let own;
        let prepared = match &grass.prepared {
            Some(done) => &*done.0,
            None => {
                own = prepare(&loaded.textures, grass);
                &own
            }
        };
        let (group_of, flora_kinds, slots) =
            (&prepared.group_of, &prepared.flora_kinds, &prepared.slots);
        let groups = &prepared.groups;
        let clock = std::time::Instant::now();
        let group_art: Vec<Option<Handle<Image>>> = prepared
            .group_images
            .iter()
            .map(|image| image.as_ref().map(|image| images.add(image.clone())))
            .collect();
        let group_relief: Vec<Option<Handle<Image>>> = prepared
            .group_reliefs
            .iter()
            .map(|image| image.as_ref().map(|image| images.add(image.clone())))
            .collect();
        let group_maps: Vec<Option<Handle<Image>>> = prepared
            .group_maps
            .iter()
            .map(|image| image.as_ref().map(|image| images.add(image.clone())))
            .collect();
        let group_lists: Vec<Handle<ShaderBuffer>> = prepared
            .group_bytes
            .iter()
            .map(|bytes| {
                buffers.add(ShaderBuffer::new(
                    bytes.clone(),
                    RenderAssetUsages::RENDER_WORLD,
                ))
            })
            .collect();
        info!(
            "flora timing: groups {} ms (spawn, entities and buffers)",
            clock.elapsed().as_millis()
        );
        let mut floor_colours = kjk_game::grass_blades::FloorColours::default();
        // A test (`KJK_FLORA_LOG`): each group's patches, lists (the indirect
        // draws of one view), plants, and triangles, without and with the
        // padding of every shape to its group's longest (`Shapes::lengths`).
        let mut drawn_counts = vec![(0usize, 0usize, 0usize, 0usize, 0usize); groups.len()];
        let art = images.add(grass_art(art, enhanced));
        let mut lightmaps = std::collections::BTreeMap::new();
        for (patch_index, patch) in grass.patches.iter().enumerate() {
            let initial_visibility = if grass_on && (!is_active || culling.shows(patch.room)) {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            let ground_name = patch.ground_lightmap.as_ref().filter(|name| {
                patch.lightmap.is_none() && loaded.textures.contains_key(name.as_str())
            });
            let lightmap = patch.lightmap.as_ref().or(ground_name).and_then(|name| {
                let texture = loaded.textures.get(name)?;
                Some(
                    lightmaps
                        .entry(name)
                        .or_insert_with(|| images.add(scene::material_image(texture)))
                        .clone(),
                )
            });
            let linear_lightmap = patch.lightmap.as_ref().or(ground_name).is_some_and(|name| {
                loaded
                    .textures
                    .get(name)
                    .is_some_and(|t| t.encoding == asset_odyssey::texture::Encoding::Rgba16Float)
            });
            let vertex_lit =
                patch.lightmap.is_none() && loaded.lightmaps && !loaded.probes.rooms.is_empty();
            if vertex_lit && is_active {
                *lit_for = Some(suns);
            }
            let colors: Option<Vec<[f32; 4]>> = vertex_lit.then(|| {
                patch
                    .tufts
                    .iter()
                    .map(|tuft| {
                        unlightmapped_tuft_color((loaded, &suns), patch.room, tuft.position)
                    })
                    .collect()
            });
            let material = GrassMaterial {
                params: params(
                    grass,
                    loaded,
                    patch.lightmap.is_some() && lightmap.is_some(),
                    ground_name.is_some() && lightmap.is_some(),
                    linear_lightmap,
                    vertex_lit,
                    patch.origin,
                ),
                art: Some(art.clone()),
                lightmap,
                clock: CLOCK,
                probes: kjk_game::light_probes::AREA_PROBES,
                lights: kjk_game::lights::AREA_LIGHTS,
                doorway: NO_CUT,
                motion: false,
                contact: contact.0,
                shaped: None,
                strand: 0,
                relief: None,
                leaf_maps: None,
            };
            if let (false, Some(blades)) = (groups.is_empty(), &patch.blades) {
                // A tuft that grows nothing is left out. The flora's layers that
                // cast shadows (`flora::Layer::shadows`) are drawn apart from
                // the rest, so only they are in the sun's shadow map, and each
                // group of kinds apart from the others.
                let kinds = flora_kinds.get(patch_index).and_then(Option::as_deref);
                let casts = |i: usize| {
                    flora.is_some_and(|f| {
                        f.layers
                            .get(usize::from(blades.layer[i]))
                            .is_some_and(|l| l.shadows)
                    })
                };
                let group_at = |i: usize| {
                    kinds
                        .and_then(|k| k.get(i))
                        .and_then(|plant| group_of.get(usize::from(*plant)))
                        .copied()
                        .unwrap_or(0)
                };
                let floor: Vec<[f32; 4]> = blades
                    .floor
                    .iter()
                    .map(|under| {
                        under.as_ref().map_or([0.0; 4], |(name, uv)| {
                            floor_colours.at(&loaded.textures, name, *uv)
                        })
                    })
                    .collect();
                for (group, shapes) in groups.iter().enumerate() {
                    for casting in [false, true] {
                        let kept: Vec<usize> = (0..blades.tufts.len())
                            .filter(|i| {
                                casts(*i) == casting
                                    && group_at(*i) == group
                                    && kinds
                                        .is_none_or(|k| k.get(*i) != Some(&kjk_game::flora::NONE))
                            })
                            .collect();
                        if kept.is_empty() {
                            continue;
                        }
                        let tufts: Vec<_> = kept.iter().map(|i| blades.tufts[*i]).collect();
                        let numbers: Vec<u32> = kept.iter().map(|i| *i as u32).collect();
                        let ground: Vec<_> = kept
                            .iter()
                            .filter_map(|i| blades.ground.get(*i).copied())
                            .collect();
                        let tuft_floor: Option<Vec<[f32; 4]>> = (!floor.is_empty()).then(|| {
                            kept.iter()
                                .map(|i| floor.get(*i).copied().unwrap_or([0.0; 4]))
                                .collect()
                        });
                        // The kind each tuft is drawn as: its layer's own of its
                        // plant (`Shapes::with_layers`).
                        let drawn: Option<Vec<u8>> = kinds.map(|k| {
                            kept.iter()
                                .map(|i| {
                                    slots
                                        .get(usize::from(blades.layer[*i]))
                                        .and_then(|slot| slot.get(usize::from(k[*i])))
                                        .copied()
                                        .unwrap_or(0)
                                })
                                .collect()
                        });
                        let blade_colors: Option<Vec<[f32; 4]>> = vertex_lit.then(|| {
                            tufts
                                .iter()
                                .map(|tuft| {
                                    unlightmapped_tuft_color(
                                        (loaded, &suns),
                                        patch.room,
                                        tuft.position,
                                    )
                                })
                                .collect()
                        });
                        let light_ways: Vec<u32> = tufts
                            .iter()
                            .map(|tuft| probe_light_way(loaded, patch.room, tuft.position))
                            .collect();
                        // The tuft list sorted by 16 m square, for the cull
                        // (`flora_cull`). Each tuft's shape is picked by its
                        // own number in the patch (`Shapes::tuft_bytes`), so
                        // the list is made first and sorted after.
                        let order = flora_cull::order(&tufts);
                        let bytes = flora_cull::reordered(
                            &shapes.tuft_bytes(
                                &tufts,
                                Some(&numbers),
                                &ground,
                                blade_colors.as_deref(),
                                drawn.as_deref(),
                                tuft_floor.as_deref(),
                                Some(&light_ways),
                            ),
                            &order,
                        );
                        let sorted: Vec<Tuft> = order.iter().map(|&i| tufts[i]).collect();
                        let cull = flora_cull::CullBlock::new(
                            shapes,
                            &sorted,
                            &bytes,
                            grass.quad_size,
                            grass.wind,
                        );
                        let tuft_list =
                            buffers.add(ShaderBuffer::new(bytes, RenderAssetUsages::RENDER_WORLD));
                        let mut shaped = material.clone();
                        shaped.contact = true;
                        shaped.shaped = Some((tuft_list, group_lists[group].clone()));
                        if let Some(own) = &group_art[group] {
                            shaped.art = Some(own.clone());
                        }
                        shaped.relief = group_relief[group].clone();
                        shaped.leaf_maps = group_maps[group].clone();
                        // The tallest plant's reach about its point.
                        let tallest = flora.map_or(1.3, |f| {
                            kept.iter()
                                .map(|i| {
                                    let plant = kinds.and_then(|k| k.get(*i)).copied().unwrap_or(0);
                                    f.top_m(plant, blades.tufts[*i].size)
                                })
                                .fold(0.0, f32::max)
                                * 1.05
                                / grass.quad_size.max(0.1)
                        });
                        let wide = grass.quad_size * tallest.max(1.3);
                        let counts = &mut drawn_counts[group];
                        counts.0 += 1;
                        counts.1 += cull.lists().iter().filter(|l| l.capacity > 0).count();
                        counts.2 += tufts.len();
                        let shape_lists = cull.lists().len().min(shapes.lengths().len());
                        counts.3 += cull.lists()[..shape_lists]
                            .iter()
                            .map(|l| l.capacity as usize * l.vertices as usize / 3)
                            .sum::<usize>();
                        counts.4 += tufts.len() * shapes.vertices / 3;
                        // The mesh only gives the patch a vertex layout: its
                        // draws (`flora_cull::DrawFloraLists`) bind the cull's
                        // lists in its place. Each patch is its own draw, so the
                        // draw finds its own lists.
                        let mut entity = commands.spawn((
                            (
                                GrassOf(patch.room),
                                scene::RoomPart(patch.room),
                                CellMember(cell),
                                CutsItself,
                            ),
                            GrassShaped,
                            flora_cull::FloraCull(std::sync::Arc::new(cull)),
                            bevy::render::batching::NoAutomaticBatching,
                            Mesh3d(meshes.add(kjk_game::grass_blades::blank_mesh(3))),
                            MeshMaterial3d(materials.add(shaped)),
                            bounds(&tufts, wide, grass.wind),
                            Transform::IDENTITY,
                            Visibility::Hidden,
                            game_render::warmup::WarmupMesh(WARMUP_LIGHTMAPPED),
                        ));
                        if !casting {
                            entity.insert(bevy::light::NotShadowCaster);
                        }
                        if !is_active {
                            entity.insert(DormantCell);
                        }
                        let entity = entity.id();
                        commands.entity(root).add_child(entity);
                    }
                }
            }
            if patch.tufts.is_empty() {
                continue;
            }
            let material = materials.add(material);
            let Some(side) = side else {
                let entity = commands
                    .spawn((
                        patch_bundle(
                            patch.room,
                            (&patch.tufts, &patch.ground),
                            colors.as_deref(),
                            grass,
                            initial_visibility,
                            (&mut meshes, &material),
                        ),
                        CellMember(cell),
                    ))
                    .id();
                if !is_active {
                    commands.entity(entity).insert(DormantCell);
                }
                commands.entity(root).add_child(entity);
                continue;
            };
            for chunk in chunks(&patch.tufts, side) {
                let tufts: Vec<Tuft> = chunk.iter().map(|&index| patch.tufts[index]).collect();
                let ground: Vec<[f32; 3]> = chunk
                    .iter()
                    .filter_map(|&index| patch.ground.get(index).copied())
                    .collect();
                let colors: Option<Vec<[f32; 4]>> = colors
                    .as_ref()
                    .map(|colors| chunk.iter().map(|&index| colors[index]).collect());
                let bundle = patch_bundle(
                    patch.room,
                    (&tufts, &ground),
                    colors.as_deref(),
                    grass,
                    initial_visibility,
                    (&mut meshes, &material),
                );
                let range = chunk_range(&bundle.3, FAR_M);
                let entity = commands.spawn((bundle, range, CellMember(cell))).id();
                if !is_active {
                    commands.entity(entity).insert(DormantCell);
                }
                commands.entity(root).add_child(entity);
            }
        }
        info!(
            "flora timing: spawned {} ms (spawn, entities and buffers)",
            clock.elapsed().as_millis()
        );
        if std::env::var_os("KJK_FLORA_LOG").is_some() {
            for (group, (patches, lists, plants, triangles, padded)) in
                drawn_counts.iter().enumerate()
            {
                let names: Vec<&str> = flora.map_or_else(Vec::new, |f| {
                    f.kinds
                        .iter()
                        .zip(group_of.iter())
                        .filter(|(_, g)| **g == group)
                        .map(|(k, _)| k.name.as_str())
                        .collect()
                });
                let simple = groups
                    .get(group)
                    .and_then(|shapes| shapes.simple())
                    .map_or(0, |simple| simple.drawn / 3);
                info!(
                    "flora group {group} {names:?}: {patches} patches, {lists} lists, {plants} plants, {triangles} triangles ({padded} padded), {simple} triangles in the simple form of a plant"
                );
            }
        }
    }
}

/// A patch's components (`patch_bundle`). Its bounds (`.3`) also give a
/// chunk its drawing range.
type PatchBundle = (
    (GrassOf, scene::RoomPart, CutsItself),
    Mesh3d,
    MeshMaterial3d<GrassMaterial>,
    Aabb,
    NoAutoAabb,
    Transform,
    Visibility,
    bevy::light::NotShadowCaster,
    game_render::warmup::WarmupMesh,
);

/// The components of one grass entity: its room, its mesh of `tufts`, its
/// material, and its box grown by the sway (`bounds`). The box is marked
/// `NoAutoAabb`, because Bevy would otherwise replace it with the mesh's own
/// box, which leaves out how far the wind pushes the blades' tops. Initial
/// visibility matches the grass option and room culling so rebuilt patches
/// neither flash in hidden rooms nor disappear for a frame in shown ones.
fn patch_bundle(
    room: usize,
    (tufts, ground): (&[Tuft], &[[f32; 3]]),
    colors: Option<&[[f32; 4]]>,
    grass: &SceneGrass,
    visibility: Visibility,
    (meshes, material): (&mut Assets<Mesh>, &Handle<GrassMaterial>),
) -> PatchBundle {
    (
        (GrassOf(room), scene::RoomPart(room), CutsItself),
        Mesh3d(meshes.add(patch_mesh(tufts, ground, colors, grass.quad_size))),
        MeshMaterial3d(material.clone()),
        bounds(tufts, grass.quad_size, grass.wind),
        NoAutoAabb,
        Transform::IDENTITY,
        visibility,
        bevy::light::NotShadowCaster,
        game_render::warmup::WarmupMesh(if colors.is_some() {
            WARMUP_VERTEX_LIT
        } else {
            WARMUP_LIGHTMAPPED
        }),
    )
}

/// Each room's grass shown when the room is (and the option is on: while
/// it is off `option` keeps every patch hidden), and the grass in the dump.
#[allow(clippy::type_complexity)]
fn show(
    primary: PrimaryScene,
    culling: Res<Culling>,
    display: Option<Res<Display>>,
    mut patches: Query<
        (
            &GrassOf,
            Has<GrassShaped>,
            &mut Visibility,
            &GlobalTransform,
            &Aabb,
            Option<&VisibilityRange>,
        ),
        Without<DormantCell>,
    >,
    (scenes, mut dormant): (
        Option<Res<ActiveScenes>>,
        Query<(&CellMember, Has<GrassShaped>, &mut Visibility), (With<GrassOf>, With<DormantCell>)>,
    ),
    cameras: Query<&GlobalTransform, With<scene::FlyCamera>>,
    contact: Res<GrassContact>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    let Some(scene) = primary.get() else { return };
    let on = display.is_none_or(|display| display.grass);
    let eye = cameras.single().ok().map(GlobalTransform::translation);
    // On the Ultra path an area with shaped grass draws it in place of its
    // patches; off it, the shaped grass is hidden.
    let shaped_here = contact.0 && patches.iter().any(|(_, shaped, ..)| shaped);
    let (mut entities, mut shown, mut in_range) = (0, 0, 0);
    for (room, shaped, mut visibility, place, bounds, range) in &mut patches {
        let visible = on && culling.shows(room.0) && shaped == shaped_here;
        entities += 1;
        shown += usize::from(visible);
        // What `VisibilityRange` leaves of the shown grass for the scene
        // camera, counted for the dump.
        in_range += usize::from(
            visible
                && dump_due.0
                && range.is_none_or(|range| {
                    eye.is_none_or(|eye| {
                        let middle = place.transform_point(Vec3::from(bounds.center));
                        !range.is_culled(eye.distance(middle))
                    })
                }),
        );
        if on {
            visibility.set_if_neq(if visible {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }
    // The grass of a cell that is seen through a doorway. `doorway_view`
    // leaves out the rooms that the doorway does not show. The cull places
    // the shaped plants by the root of the shown cell, so those of another
    // cell stay hidden.
    if on && let Some(scenes) = scenes.filter(|scenes| scenes.sees_any()) {
        for (member, is_shaped, mut visibility) in &mut dormant {
            if scenes.is_seen(member.0) && !is_shaped {
                visibility.set_if_neq(Visibility::Inherited);
            }
        }
    }
    if dump_due.0
        && let Some(grass) = &scene.grass
    {
        let art = scene.textures.get(&grass.texture);
        facts.0.insert(
            "grass".into(),
            serde_json::json!({
                "texture": grass.texture,
                "missing_texture": grass.missing_texture,
                "encoding": art.map(|art| format!("{:?}", art.encoding)),
                "mips": art.map(|art| art.mips.len()),
                "size": art.map(|art| [art.width, art.height]),
                "alpha": art.map(alpha_shares),
                "entities": entities,
                "shown": shown,
                "in_range": in_range,
                "chunk_m": chunk_side(),
                "tufts": grass.patches.iter().map(|patch| patch.tufts.len()).sum::<usize>(),
                "patches": grass
                    .patches
                    .iter()
                    .map(|patch| serde_json::json!({
                        "room": patch.room,
                        "tufts": patch.tufts.len(),
                    }))
                    .collect::<Vec<_>>(),
            }),
        );
    }
}

/// The share of the grass texture's first-level texels whose alpha is at
/// most the alpha test (0.4), between it and 0.95, and at least 0.95, in
/// percent, for the dump.
fn alpha_shares(art: &asset_odyssey::texture::TextureIr) -> [f64; 3] {
    let decoded = art.decoded();
    let Some(first) = decoded.mips.first() else {
        return [0.0; 3];
    };
    let mut counts = [0u64; 3];
    for pixel in first.as_chunks::<4>().0 {
        let alpha = f32::from(pixel[3]) / 255.0;
        let bucket = if alpha <= ALPHA_TEST {
            0
        } else if alpha < 0.95 {
            1
        } else {
            2
        };
        counts[bucket] += 1;
    }
    let total = counts.iter().sum::<u64>().max(1) as f64;
    counts.map(|count| (count as f64 / total * 1000.0).round() / 10.0)
}

/// The options' grass: hidden while it is off, and let go (shown, for
/// `show` to narrow to the visible rooms) when it comes on, at once and
/// for patches that have just arrived. Only `Visibility` changes: nothing
/// is despawned or rebuilt.
fn option(
    display: Option<Res<Display>>,
    mut patches: Query<&mut Visibility, With<GrassOf>>,
    arrived: Query<(), Added<GrassOf>>,
) {
    let Some(display) = display else { return };
    if !display.is_changed() && arrived.is_empty() {
        return;
    }
    let wanted = if display.grass {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut patches {
        visibility.set_if_neq(wanted);
    }
}

/// Whether the grass is drawn on the Ultra path (see the module docs).
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq)]
pub struct GrassContact(pub bool);

/// The Ultra path's choice, made again each frame, and every patch's
/// material moved to it when it changes.
fn contact_mode(
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    cameras: Query<(), (With<MotionVectorPrepass>, kjk_game::scene_view::SceneCamera)>,
    mut contact: ResMut<GrassContact>,
    patches: Query<&MeshMaterial3d<GrassMaterial>, (With<GrassOf>, Without<GrassShaped>)>,
    shaped: Query<(), With<GrassShaped>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
) {
    let visual = kjk_game::visual_settings::active(visual.as_deref());
    let wanted = lighting.is_some_and(|lighting| lighting.enhanced())
        && visual.contact_shadows
        && kjk_game::render_options::contact_shadows_enabled()
        && !cameras.is_empty()
        && !shaped.is_empty();
    contact.set_if_neq(GrassContact(wanted));
    for material in &patches {
        if materials
            .get(&material.0)
            .is_some_and(|material| material.contact != wanted)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.contact = wanted;
        }
    }
}

/// The motion twins, one under each patch or chunk while a scene camera
/// has a motion prepass and the grass is off the Ultra path, none
/// otherwise (see the module docs). The chunks of one patch share one twin
/// material. A twin keeps its patch's box, `NoAutoAabb` and distance range,
/// so it is drawn exactly when its patch is.
#[allow(clippy::type_complexity)]
fn twins(
    cameras: Query<(), (With<Camera3d>, With<MotionVectorPrepass>)>,
    contact: Res<GrassContact>,
    patches: Query<
        (
            Entity,
            &Mesh3d,
            &MeshMaterial3d<GrassMaterial>,
            &Aabb,
            Option<&VisibilityRange>,
        ),
        (With<GrassOf>, Without<GrassShaped>),
    >,
    added_patches: Query<(), Added<GrassOf>>,
    twins: Query<(Entity, &ChildOf), With<GrassMotion>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
    mut commands: Commands,
) {
    if cameras.is_empty() || contact.0 {
        for (twin, _) in &twins {
            commands.entity(twin).despawn();
        }
        return;
    }
    // Fast path on steady-state frames: every patch already has its motion twin.
    if added_patches.is_empty() && twins.iter().len() == patches.iter().len() {
        return;
    }
    let twinned: std::collections::HashSet<Entity> =
        twins.iter().map(|(_, parent)| parent.parent()).collect();
    let mut made = std::collections::HashMap::new();
    for (patch, mesh, material, bounds, range) in &patches {
        if twinned.contains(&patch) {
            continue;
        }
        let twin = match made.get(&material.0.id()) {
            Some(twin) => Handle::clone(twin),
            None => {
                let Some(mut twin) = materials.get(&material.0).cloned() else {
                    continue;
                };
                twin.motion = true;
                twin.contact = false;
                let twin = materials.add(twin);
                made.insert(material.0.id(), twin.clone());
                twin
            }
        };
        let mut child = commands.spawn((
            (GrassMotion, DrawnWith(patch)),
            bevy::light::NotShadowCaster,
            mesh.clone(),
            MeshMaterial3d(twin),
            *bounds,
            NoAutoAabb,
            Transform::IDENTITY,
            Visibility::Inherited,
        ));
        if let Some(range) = range {
            child.insert(range.clone());
        }
        let child = child.id();
        commands.entity(patch).add_child(child);
    }
}

/// Binds the openings of the doorways in the picture to the grass of their
/// cells and to its motion twins. Nothing changes while the same cells are
/// seen, since the camera's way changes only what is in the buffers.
#[allow(clippy::type_complexity)]
fn cut_at_doorways(
    cuts: Res<Cuts>,
    added: Query<(), Or<(Added<GrassOf>, Added<GrassMotion>)>>,
    patches: Query<
        (
            &CellMember,
            &MeshMaterial3d<GrassMaterial>,
            Option<&Children>,
        ),
        With<GrassOf>,
    >,
    twins: Query<&MeshMaterial3d<GrassMaterial>, With<GrassMotion>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
) {
    if !cuts.is_changed() && (cuts.is_empty() || added.is_empty()) {
        return;
    }
    for (member, material, children) in &patches {
        let wanted = cuts.of(member.0).unwrap_or(&NO_CUT);
        let below = children.into_iter().flatten();
        let own_twins = below.filter_map(|child| twins.get(*child).ok());
        for material in own_twins.chain([material]) {
            if (materials.get(&material.0)).is_none_or(|had| had.doorway == *wanted) {
                continue;
            }
            if let Some(mut material) = materials.get_mut(&material.0) {
                let flags = material.params.shape.w as u32 & !CUT;
                let cut = if *wanted == NO_CUT { 0 } else { CUT };
                material.params.shape.w = (flags | cut) as f32;
                material.doorway = wanted.clone();
            }
        }
    }
}

/// The sway's clock, written to `CLOCK` each frame it moves on, with its
/// reading the frame before. Nothing is written in an area without grass,
/// nor while the clock stands still.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn blow(
    patches: Query<(), Or<(With<GrassOf>, With<flora_cull::FloraCull>)>>,
    shaped: Query<&GlobalTransform, (With<flora_cull::FloraCull>, Without<DormantCell>)>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (time, held): (Res<Time>, Res<AnimationTime>),
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    origin: Option<Res<scene::RenderOrigin>>,
    cameras: Query<&Msaa, kjk_game::scene_view::SceneCamera>,
    eyes: Query<(&Camera, &GlobalTransform), kjk_game::scene_view::SceneCamera>,
    (contact, frame): (Res<GrassContact>, Res<bevy::diagnostic::FrameCount>),
    character: Option<Res<kjk_game::scene::ControlledAt>>,
    (view, mut cull): (Res<FloraView>, ResMut<flora_cull::FloraCullFrame>),
    mut written: Local<[Vec4; CLOCK_VECS]>,
) {
    if patches.is_empty() {
        return;
    }
    let seconds = scene::animation_seconds(&time, &held);
    let linear = if kjk_game::rolloff::linear_main_active(lighting.as_deref(), &cameras) {
        1.0
    } else {
        0.0
    };
    let grass_phase = origin.as_deref().map_or(0.0, |o| {
        if o.origin_mm == [0, 0, 0] {
            return 0.0;
        }
        let [gx, gy, _] = o.origin_game_m_f64();
        // `base.x + base.z` in Bevy space equals `gx - gy` in game space.
        ((gx - gy) * 0.3).rem_euclid(std::f64::consts::TAU) as f32
    });
    let dither = if contact.0 {
        (frame.0 % 64) as f32
    } else {
        0.0
    };
    let now = Vec4::new(seconds, written[0].x, linear, dither);
    let eye = eyes
        .iter()
        .filter(|(camera, _)| camera.is_active)
        .max_by_key(|(camera, _)| camera.order)
        .map(|(_, at)| at.translation());
    // The character's chest: its feet (game space) a metre up, in Bevy's
    // space as the scene's root turns it.
    let chest = character
        .and_then(|at| at.0)
        .map(|feet| scene::to_bevy_world(feet + Vec3::Z * CHEST_M, origin.as_deref()));
    // The shaped grass's transform: its patches stand under the scene's
    // root with no transform of their own. The last frame's is the one
    // written then.
    let world_from_local = shaped
        .iter()
        .next()
        .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix);
    let last = if written[3..7] == [Vec4::ZERO; 4] {
        world_from_local
    } else {
        Mat4::from_cols(written[3], written[4], written[5], written[6])
    };
    let mut clock = [Vec4::ZERO; CLOCK_VECS];
    clock[0] = now;
    clock[1] = eye.map_or(Vec4::ZERO, |e| e.extend(1.0));
    clock[2] = chest.map_or(Vec4::ZERO, |c| c.extend(CAMERA_FADE_M));
    clock[3..7].copy_from_slice(&world_from_local.to_cols_array_2d().map(Vec4::from_array));
    clock[7..11].copy_from_slice(&last.to_cols_array_2d().map(Vec4::from_array));
    clock[11] = Vec4::new(grass_phase, 0.0, 0.0, 0.0);
    *cull = flora_cull::FloraCullFrame {
        eye,
        world_from_local,
        flat: *view != FloraView::Plants,
    };
    if clock != *written
        && let Some(mut buffer) = buffers.get_mut(&CLOCK)
    {
        kjk_game::shader_data::set(&mut buffer, &clock);
        *written = clock;
    }
}

/// The main character's chest stands this high over its feet (metres).
const CHEST_M: f32 = 1.1;
/// The four-number rows of `CLOCK`.
const CLOCK_VECS: usize = 12;
/// Plants that fade for the main character (`flora::Layer::camera_fade`)
/// fade within this many metres of the line from the camera to its chest.
const CAMERA_FADE_M: f32 = 0.9;

/// The option: the setting reads back, and the option system only shows
/// and hides (the same entity, whatever the option does).
#[cfg(feature = "probes")]
fn option_probes() -> Checks {
    let mut settings = kjk_game::settings::Settings::defaults();
    let on = settings.display().grass;
    settings.apply("display.grass", "false");
    let read = check(on && !settings.display().grass, format!("{on} then off"));

    #[derive(Component)]
    struct Marker;
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Display>()
        .add_systems(Update, option);
    let grass = app
        .world_mut()
        .spawn((GrassOf(0), Marker, Visibility::Inherited))
        .id();
    let step = |app: &mut App, shown: bool| {
        app.world_mut().resource_mut::<Display>().grass = shown;
        app.update();
        (
            app.world().get::<Visibility>(grass).copied(),
            app.world().get::<Marker>(grass).is_some(),
        )
    };
    let (off, kept_off) = step(&mut app, false);
    let (back, kept_back) = step(&mut app, true);
    let toggled = check(
        off == Some(Visibility::Hidden)
            && back == Some(Visibility::Inherited)
            && kept_off
            && kept_back,
        format!(
            "off {off:?}, back {back:?}, same entity {}",
            kept_off && kept_back
        ),
    );
    vec![
        ("grass_option", read),
        ("grass_option_hides_not_rebuilds", toggled),
    ]
}

/// The grass a module's entry area is drawn with, built without an app:
/// placed the same twice, none in an area without grass, and no patches
/// when the install lacks the area's texture; and the option's own checks.
#[cfg(feature = "probes")]
pub fn probes() -> Checks {
    let mut checks = option_probes();
    checks.extend(scene_probes());
    checks
}

#[cfg(feature = "probes")]
fn scene_probes() -> Checks {
    use asset_odyssey::module::ModuleIr;
    use vfs::Game;
    use vfs::resolver::Resolver;

    use kjk_game::viewer;
    let discovery = kjk_game::discover();
    if discovery.get(Game::Kotor1).is_none() {
        return vec![("grass_in_scenes", Ok(not_installed(Game::Kotor1)))];
    }
    let opened = |module: &str| -> Result<(Resolver, ModuleIr, usize), String> {
        let resolver = viewer::resolver(&discovery, Game::Kotor1, Some(module))?;
        let ir = ModuleIr::build(module, &viewer::ResolverSource(&resolver))
            .map_err(|refusal| format!("{module}: {refusal:?}"))?;
        let area = ir
            .areas
            .iter()
            .position(|area| area.resref == ir.entry_area)
            .ok_or(format!("{module}: no entry area"))?;
        Ok((resolver, ir, area))
    };
    let scene = |(resolver, ir, area): &(Resolver, ModuleIr, usize)| {
        viewer::module_scene(resolver, Game::Kotor1, ir, *area)
    };
    let tufts = |scene: &LoadedScene| -> usize {
        scene
            .grass
            .iter()
            .flat_map(|grass| &grass.patches)
            .map(|patch| patch.tufts.len())
            .sum()
    };
    let seeded = opened("danm14aa").and_then(|dan| {
        let (first, second) = (scene(&dan)?, scene(&dan)?);
        let patches = first.grass.as_ref().map_or(0, |grass| grass.patches.len());
        let shown = first.grass.as_ref().is_some_and(|grass| {
            !grass.missing_texture && grass.patches.iter().any(|patch| !patch.tufts.is_empty())
        });
        let same = first.grass.as_ref().map(|grass| &grass.patches)
            == second.grass.as_ref().map(|grass| &grass.patches);
        check(
            shown && same,
            format!(
                "danm14aa: {patches} patches, {} tufts, the same twice: {same}",
                tufts(&first)
            ),
        )
    });
    let none = opened("end_m01aa").and_then(|end| {
        let built = scene(&end)?;
        check(
            built.grass.is_none(),
            format!("end_m01aa: grass {}", built.grass.is_some()),
        )
    });
    let missing = opened("danm14aa").and_then(|(resolver, mut ir, area)| {
        let grass = ir.areas[area].grass.as_mut().ok_or("danm14aa: no grass")?;
        grass.texture = "nosuchtexture".into();
        let built = scene(&(resolver, ir, area))?;
        let grass = built.grass.as_ref().ok_or("no grass drawn")?;
        check(
            grass.missing_texture && grass.patches.is_empty(),
            format!(
                "nosuchtexture: missing {}, {} patches",
                grass.missing_texture,
                grass.patches.len()
            ),
        )
    });
    vec![
        ("grass_scene_seeded", seeded),
        ("grass_scene_none", none),
        ("grass_missing_texture", missing),
    ]
}

/// The grass's culling under Enhanced lighting: the cutting into squares,
/// the boxes Bevy must not replace, the distance at which a square is left
/// out, and the texture each lighting mode draws.
#[cfg(feature = "probes")]
pub fn culling_probes() -> Checks {
    vec![
        (
            "grass_chunks_preserve_exact_tuft_count",
            chunk_count_probe(),
        ),
        ("grass_no_auto_aabb_keeps_sway_margin", kept_bounds_probe()),
        ("grass_distance_cull_respects_far_m", far_range_probe()),
        (
            "hanging_boxes_hold_every_corner",
            hanging_strands::boxes_probe(),
        ),
        (
            "hanging_sway_stays_in_cull_spheres",
            hanging_strands::sway_probe(),
        ),
        ("grass_mips_use_040_cutoff_and_restore_classic", art_probe()),
        ("flora_cull_lists_hold_every_plant", cull_lists_probe()),
        (
            "grass_warmup_pairs_match_vertex_color_attribute",
            warmup_pairs_probe(),
        ),
        (
            "grass_waits_until_a_hidden_cell_is_complete",
            hidden_cell_probe(),
        ),
    ]
}

/// The flora's cull data (`flora_cull::CullBlock`) for the sample tufts,
/// drawn as the prototype blades (eight shapes, no picture): every plant
/// is in exactly one shape's list and one 16 m square, the squares follow
/// the sorted order, and each square's box holds its plants' points.
#[cfg(feature = "probes")]
fn cull_lists_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr, made_mips};
    let area = TextureIr {
        width: 32,
        height: 32,
        encoding: Encoding::Rgba8,
        mips: made_mips(vec![90u8; 32 * 32 * 4], 32, 32),
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let shapes = kjk_game::grass_blades::Shapes::new(kjk_game::grass_blades::Shape::Blades, &area)
        .ok_or("the prototype blades did not build")?;
    let tufts = sample_tufts();
    let order = flora_cull::order(&tufts);
    let bytes = flora_cull::reordered(
        &shapes.tuft_bytes(&tufts, None, &[], None, None, None, None),
        &order,
    );
    let sorted: Vec<Tuft> = order.iter().map(|&i| tufts[i]).collect();
    let block = flora_cull::CullBlock::new(&shapes, &sorted, &bytes, 1.0, 1.5);
    let shape_lists = shapes.lengths().len();
    let listed: u32 = block.lists()[..shape_lists]
        .iter()
        .map(|l| l.capacity)
        .sum();
    let lengths_kept = block.lists()[..shape_lists]
        .iter()
        .zip(shapes.drawn())
        .all(|(list, &drawn)| list.vertices == drawn);
    let (squares, held) = block.squares_hold(&sorted);
    let indexed = shapes.index_holds_every_triangle();
    let mut cells: Vec<(i32, i32)> = sorted
        .iter()
        .map(|t| square_of(t, flora_cull::SQUARE_M))
        .collect();
    cells.dedup();
    check(
        listed as usize == tufts.len() && lengths_kept && held && squares == cells.len() && indexed,
        format!(
            "{} tufts, {listed} in {shape_lists} shape lists, own lengths {lengths_kept}, {squares} squares for {} runs of one square, boxes hold their points {held}, the index gives back every triangle {indexed}",
            tufts.len(),
            cells.len()
        ),
    )
}

/// Tufts on a jittered grid from -40 m to 40 m in game X and Y, at a
/// slope in Z, a few on the squares' edges.
#[cfg(feature = "probes")]
fn sample_tufts() -> Vec<Tuft> {
    let mut tufts = Vec::new();
    for i in 0..400u32 {
        let x = (i % 20) as f32 * 4.0 - 40.0 + (i % 7) as f32 * 0.31;
        let y = (i / 20) as f32 * 4.0 - 40.0 + (i % 5) as f32 * 0.17;
        tufts.push(Tuft {
            position: [x, y, 0.1 * x + 3.0],
            yaw: i as f32 * 0.7,
            variant: (i % 4) as u8,
            size: 1.0 + (i % 3) as f32 * 0.1,
            lightmap_uv: [0.0, 0.0],
            up: 1.0,
            normal: [0.0, 0.0, 1.0],
        });
    }
    // Exactly on the lines between squares.
    tufts.push(Tuft {
        position: [16.0, -16.0, 0.0],
        ..tufts[0]
    });
    tufts.push(Tuft {
        position: [0.0, 32.0, 0.0],
        ..tufts[0]
    });
    tufts
}

#[cfg(feature = "probes")]
fn chunk_count_probe() -> Result<String, String> {
    let tufts = sample_tufts();
    let side = CHUNK_M;
    let squares = chunks(&tufts, side);
    let mut seen = vec![0u32; tufts.len()];
    let mut cells = std::collections::HashSet::new();
    let mut one_cell_each = true;
    for square in &squares {
        let cell_of = |index: usize| square_of(&tufts[index], side);
        let cell = cell_of(square[0]);
        one_cell_each &= square.iter().all(|&index| cell_of(index) == cell);
        one_cell_each &= cells.insert(cell);
        for &index in square {
            seen[index] += 1;
        }
    }
    let total: usize = squares.iter().map(Vec::len).sum();
    let exact = seen.iter().all(|&count| count == 1);
    check(
        total == tufts.len() && exact && one_cell_each,
        format!(
            "{} tufts in {} squares of {side} m, {total} placed, each once {exact}, one square each {one_cell_each}",
            tufts.len(),
            squares.len()
        ),
    )
}

/// A chunk and its motion twin keep the sway's box after Bevy's
/// `calculate_bounds` has run, and the twin takes the chunk's distance
/// range.
#[cfg(feature = "probes")]
fn kept_bounds_probe() -> Result<String, String> {
    use bevy::camera::visibility::calculate_bounds;
    let tufts = sample_tufts();
    let grass = SceneGrass {
        texture: "probe".into(),
        quad_size: 1.0,
        ambient: Vec3::ZERO,
        diffuse: Vec3::ZERO,
        emissive: Vec3::ZERO,
        wind: 1.5,
        patches: Vec::new(),
        missing_texture: false,
        flora: None,
        prepared: None,
    };
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<GrassMaterial>()
        .init_resource::<GrassContact>()
        .add_systems(Update, (twins, calculate_bounds).chain());
    app.world_mut()
        .spawn((Camera3d::default(), MotionVectorPrepass));
    let material = app
        .world_mut()
        .resource_mut::<Assets<GrassMaterial>>()
        .add(GrassMaterial {
            params: GrassParams::default(),
            art: None,
            lightmap: None,
            clock: CLOCK,
            probes: kjk_game::light_probes::AREA_PROBES,
            lights: kjk_game::lights::AREA_LIGHTS,
            doorway: NO_CUT,
            motion: false,
            contact: false,
            shaped: None,
            strand: 0,
            relief: None,
            leaf_maps: None,
        });
    let world = app.world_mut();
    let bundle = world.resource_scope(|_, mut meshes: Mut<Assets<Mesh>>| {
        patch_bundle(
            0,
            (&tufts, &[]),
            None,
            &grass,
            Visibility::Inherited,
            (&mut meshes, &material),
        )
    });
    let wanted = bundle.3;
    let range = chunk_range(&wanted, FAR_M);
    let chunk = world.spawn((bundle, range.clone())).id();
    app.update();
    app.update();
    let world = app.world_mut();
    let kept = world.get::<Aabb>(chunk).copied();
    let twin = world
        .query_filtered::<(Entity, &ChildOf), With<GrassMotion>>()
        .iter(world)
        .find(|(_, parent)| parent.parent() == chunk)
        .map(|(twin, _)| twin);
    let twin_box = twin.and_then(|twin| world.get::<Aabb>(twin).copied());
    let twin_range = twin.and_then(|twin| world.get::<VisibilityRange>(twin).cloned());
    let mesh_box = world.get::<Mesh3d>(chunk).and_then(|mesh| {
        world
            .resource::<Assets<Mesh>>()
            .get(&mesh.0)
            .and_then(bevy::camera::primitives::MeshAabb::get_aabb)
    });
    // The mesh's own box is smaller than the sway's: otherwise the check
    // could not tell the two apart.
    let distinct = mesh_box.is_some_and(|mesh_box| mesh_box != wanted);
    check(
        kept == Some(wanted) && twin_box == Some(wanted) && twin_range == Some(range) && distinct,
        format!(
            "chunk box kept {}, twin box kept {}, twin range kept {}, mesh box differs {distinct}",
            kept == Some(wanted),
            twin_box == Some(wanted),
            twin_range.is_some(),
        ),
    )
}

/// No tuft within `FAR_M` of a camera is in a square the camera leaves out:
/// cameras stand just inside `FAR_M` of each tuft, in eight directions.
#[cfg(feature = "probes")]
fn far_range_probe() -> Result<String, String> {
    let tufts = sample_tufts();
    let mut tested = 0usize;
    let mut culled = Vec::new();
    let mut ends = Vec::new();
    for square in chunks(&tufts, CHUNK_M) {
        let mine: Vec<Tuft> = square.iter().map(|&index| tufts[index]).collect();
        let bounds = bounds(&mine, 1.0, 1.5);
        let range = chunk_range(&bounds, FAR_M);
        ends.push(range.end_margin.end);
        let middle = Vec3::from(bounds.center);
        for tuft in &mine {
            for step in 0..8 {
                let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                let way = Vec3::new(angle.cos(), angle.sin(), 0.3).normalize();
                let eye = Vec3::from_array(tuft.position) + way * (FAR_M - 0.01);
                tested += 1;
                if range.is_culled(eye.distance(middle)) {
                    culled.push(tuft.position);
                }
            }
        }
    }
    let nearest_end = ends.iter().copied().fold(f32::INFINITY, f32::min);
    check(
        culled.is_empty() && nearest_end > FAR_M,
        format!(
            "{tested} cameras within {FAR_M} m of a tuft, {} left a tuft out, shortest range {nearest_end:.1} m",
            culled.len()
        ),
    )
}

/// Enhanced lighting's grass texture keeps the first level and scales the
/// alpha of the others at the 0.4 cut; Classic's is the stock texture.
#[cfg(feature = "probes")]
fn art_probe() -> Result<String, String> {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr, made_mips};
    // Thin blades: one column in four opaque, the rest clear.
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for (index, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let opaque = index % 4 == 0;
        *pixel = [60, 140, 40, if opaque { 255 } else { 0 }];
    }
    let stock = TextureIr {
        width: 32,
        height: 32,
        encoding: Encoding::Rgba8,
        mips: made_mips(rgba, 32, 32),
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let level = |image: &Image, level: usize| -> Vec<u8> {
        let data = image.data.as_deref().unwrap_or(&[]);
        let mut start = 0;
        let mut side = 32usize;
        for _ in 0..level {
            start += side * side * 4;
            side = (side / 2).max(1);
        }
        data.get(start..start + side * side * 4)
            .map_or_else(Vec::new, <[u8]>::to_vec)
    };
    let covered = |bytes: &[u8]| {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| f32::from(pixel[3]) / 255.0 > ALPHA_TEST)
            .count()
    };
    let classic = grass_art(&stock, false);
    let enhanced = grass_art(&stock, true);
    let plain = scene::image(&stock);
    let classic_same = classic.data == plain.data;
    let first_same = level(&enhanced, 0) == level(&plain, 0);
    let (stock_far, enhanced_far) = (covered(&level(&plain, 2)), covered(&level(&enhanced, 2)));
    check(
        classic_same && first_same && enhanced_far > stock_far,
        format!(
            "classic stock {classic_same}, first level kept {first_same}, level 2 texels over the cut: stock {stock_far}, enhanced {enhanced_far}"
        ),
    )
}

/// Lightmapped grass patches have no `ATTRIBUTE_COLOR` and must only warm
/// `grass _ 0` pairs; vertex-lit patches warm `grass _ 1`; and `stand_in`
/// skips a stale `grass _ 1` pair when its stand-in mesh lacks vertex colour.
#[cfg(feature = "probes")]
fn warmup_pairs_probe() -> Result<String, String> {
    let tufts = sample_tufts();
    let colors = vec![[1.0f32, 1.0, 1.0, 1.0]; tufts.len()];
    let grass = SceneGrass {
        texture: "probe".into(),
        quad_size: 1.0,
        ambient: Vec3::ZERO,
        diffuse: Vec3::ZERO,
        emissive: Vec3::ZERO,
        wind: 1.0,
        patches: Vec::new(),
        missing_texture: false,
        flora: None,
        prepared: None,
    };
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<GrassMaterial>>();
    let material = world
        .resource_mut::<Assets<GrassMaterial>>()
        .add(GrassMaterial {
            params: GrassParams::default(),
            art: None,
            lightmap: None,
            clock: CLOCK,
            doorway: NO_CUT,
            motion: false,
            probes: kjk_game::light_probes::AREA_PROBES,
            lights: kjk_game::lights::AREA_LIGHTS,
            contact: false,
            shaped: None,
            strand: 0,
            relief: None,
            leaf_maps: None,
        });
    let (lightmapped_bundle, vertex_lit_bundle) =
        world.resource_scope(|_, mut meshes: Mut<Assets<Mesh>>| {
            (
                patch_bundle(
                    0,
                    (&tufts, &[]),
                    None,
                    &grass,
                    Visibility::Inherited,
                    (&mut meshes, &material),
                ),
                patch_bundle(
                    0,
                    (&tufts, &[]),
                    Some(&colors),
                    &grass,
                    Visibility::Inherited,
                    (&mut meshes, &material),
                ),
            )
        });
    let lm_pairs = lightmapped_bundle.8.0;
    let vl_pairs = vertex_lit_bundle.8.0;
    let lm_ok = lm_pairs == WARMUP_LIGHTMAPPED;
    let vl_ok = vl_pairs == WARMUP_VERTEX_LIT;

    // A stale remembered `grass 0 1` against a mesh without ATTRIBUTE_COLOR must
    // be skipped by `stand_in` rather than inserting a vertex-lit material.
    let no_color_entity = world.spawn(lightmapped_bundle.1).id();
    stand_in(&["0", "1"], no_color_entity, &mut world);
    let skipped_stale = world
        .get::<MeshMaterial3d<GrassMaterial>>(no_color_entity)
        .is_none();

    // A valid `grass 0 1` against a mesh with ATTRIBUTE_COLOR must install its material.
    let color_entity = world.spawn(vertex_lit_bundle.1).id();
    stand_in(&["0", "1"], color_entity, &mut world);
    let kept_valid = world
        .get::<MeshMaterial3d<GrassMaterial>>(color_entity)
        .is_some();

    check(
        lm_ok && vl_ok && skipped_stale && kept_valid,
        format!(
            "lightmapped pairs ok={lm_ok}, vertex-lit pairs ok={vl_ok}, stale skipped={skipped_stale}, valid kept={kept_valid}"
        ),
    )
}

/// The grass of a hidden cell waits until all parts of the cell are in the
/// world. Before that the root of the cell can have an id without being
/// there.
#[cfg(feature = "probes")]
fn hidden_cell_probe() -> Result<String, String> {
    let grass = SceneGrass {
        texture: "probe".into(),
        quad_size: 1.0,
        ambient: Vec3::ZERO,
        diffuse: Vec3::ZERO,
        emissive: Vec3::ZERO,
        wind: 1.0,
        patches: vec![kjk_game::viewer::GrassPatch {
            room: 0,
            tufts: sample_tufts(),
            lightmap: None,
            origin: [0.0; 3],
            ground: Vec::new(),
            ground_lightmap: None,
            blades: None,
        }],
        missing_texture: false,
        flora: None,
        prepared: None,
    };
    let art = asset_odyssey::texture::TextureIr {
        width: 4,
        height: 4,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: asset_odyssey::texture::made_mips(vec![255; 4 * 4 * 4], 4, 4),
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let loaded = kjk_game::viewer::LoadedScene {
        textures: [("probe".to_string(), art)].into(),
        grass: Some(grass),
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<Image>()
        .init_asset::<GrassMaterial>()
        .init_asset::<ShaderBuffer>()
        .init_resource::<Culling>()
        .init_resource::<GrassContact>()
        .init_resource::<FloraRedraw>()
        .init_resource::<flora_cull::FloraCullGeneration>()
        .init_resource::<SkyNow>()
        .add_systems(Update, spawn);
    let world = app.world_mut();
    let root = world.entity_allocator().alloc();
    let mut scenes = ActiveScenes::default();
    let cell = scenes.allocate_cell(None);
    scenes.mount_hidden(cell, None, Box::new(loaded), [0; 3]);
    if let Some(entry) = scenes.entry_mut(cell) {
        entry.root = Some(root);
    }
    world.insert_resource(scenes);
    app.update();
    let count = |world: &mut World| {
        let mut patches = world.query_filtered::<&ChildOf, With<GrassOf>>();
        patches.iter(world).filter(|of| of.parent() == root).count()
    };
    let before = count(app.world_mut());
    let world = app.world_mut();
    let is_there = world.spawn_at(root, Transform::IDENTITY).is_ok();
    if let Some(entry) = world.resource_mut::<ActiveScenes>().entry_mut(cell) {
        entry.state = scene::CellRenderState::ResidentHidden;
    }
    app.update();
    let after = count(app.world_mut());
    check(
        before == 0 && is_there && after > 0,
        format!("{before} patches before the cell was complete, {after} after it"),
    )
}
