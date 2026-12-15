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

use crate::shader_checks::load_internal_asset;
use asset_odyssey::grass::Tuft;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, VisibilityRange};
use bevy::core_pipeline::prepass::MotionVectorPrepass;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::mesh::{
    Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexFormat,
};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::material_bind_groups::FallbackBuffer;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BlendComponent, BlendFactor,
    BlendOperation, BlendState, BufferBindingType, ColorWrites, PipelineCache, PreparedBindGroup,
    RenderPipelineDescriptor, ShaderStages, ShaderType, SpecializedMeshPipelineError,
    UnpreparedBindingResource,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::shader::ShaderRef;
use console::{AnimationTime, DumpDue, DumpFacts};

use crate::display::Display;
#[cfg(feature = "probes")]
use crate::probe_kit::{Checks, check, not_installed};
use crate::scene::{self, Culling, SceneContent, SceneRoot};
use crate::viewer::{LoadedScene, SceneGrass};

const SHADER: Handle<Shader> = uuid_handle!("470ea61e-cb4d-4fad-b6d0-102c4586b024");

/// Each vertex's share of the sway: 0 at the bottom edge, 1 at the top.
pub const SWAY: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassSway", 988_540_917, VertexFormat::Float32);
/// The cluster's point, the same on its four vertices: what its fade, sway
/// and drawing at all go by.
pub const BASE: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassBase", 988_540_918, VertexFormat::Float32x3);
/// The light of the ground under the cluster where the room has no
/// lightmap (`ground_light`), the same on its four vertices.
pub const GROUND: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassGround", 988_540_919, VertexFormat::Float32x3);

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
/// fade (`CAMERA_FADE_M`), 0 without a character. One buffer for all of
/// them, written once a frame (`blow`), so no material changes as the
/// grass sways.
pub const CLOCK: Handle<ShaderBuffer> = uuid_handle!("b7e2c1a4-3d59-4f86-9a0c-5e1d7f2b6c38");
/// The lists a patch without blade shapes binds in their place
/// (`GrassMaterial::shaped`): never read.
const NO_SHAPES: Handle<ShaderBuffer> = uuid_handle!("2f6c9e14-8b3a-4d57-a1e0-7c4b93d5e816");
/// The texture's alpha test (`grass.wesl`'s `ALPHA_TEST`).
const ALPHA_TEST: f32 = 0.4;

pub struct GrassPlugin;

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "grass.wesl", crate::shader_checks::wesl);
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(&CLOCK, crate::shader_data::buffer_of(&[Vec4::ZERO; 3]));
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(&NO_SHAPES, crate::shader_data::buffer_of(&[Vec4::ZERO; 16]));
        app.add_plugins((
            MaterialPlugin::<GrassMaterial>::default(),
            crate::flora_shadow::FloraShadowPlugin,
        ))
        .init_resource::<GrassContact>()
        .init_resource::<FloraRedraw>()
        .init_resource::<FloraView>()
        .add_systems(
            Update,
            // Before the warm-up, which reads the patches' meshes.
            // It also runs when the lighting changes between Classic
            // and Enhanced, and does nothing in other frames.
            spawn.after(scene::spawn_scene).before(crate::warmup::start),
        )
        .add_systems(
            Update,
            (
                option.before(show),
                show.after(scene::RoomsCulled),
                contact_mode.before(twins),
                flora_view,
                twins,
                blow,
            ),
        );
    }
}

/// Changed when the loaded scene's grass was placed again without the
/// scene changing (`viewer::rebuild_flora`): the grass is spawned again.
#[derive(Resource, Default)]
pub struct FloraRedraw(pub u64);

/// How the shaped grass is drawn: as plants, or as a map of the plants,
/// unlit and with no fade, for a look at where each grows. The game always
/// draws plants. kjk Studio's `flora view` command chooses.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloraView {
    #[default]
    Plants,
    /// Each layer in the colour of its height: feet pale green, hips
    /// yellow, head red, above blue.
    Layers,
    /// Each plant kind in its flora file's `map` colour.
    Kinds,
}

impl FloraView {
    /// Its flags in `GrassParams::shape.w`.
    fn flags(self) -> u32 {
        match self {
            FloraView::Plants => 0,
            FloraView::Layers => FLAT_LAYERS,
            FloraView::Kinds => FLAT_KINDS,
        }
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
    let wanted = view.flags();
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

/// A room's grass mesh: the room's index in `LoadedScene::rooms`.
#[derive(Component)]
pub struct GrassOf(pub usize);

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
    /// +X+Y, game space). The sway's clock is `CLOCK`.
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
    /// A motion twin's (see the module docs): drawn in the prepass alone.
    pub motion: bool,
    /// Drawn on the Ultra path (`GrassContact`).
    pub contact: bool,
    /// A shaped patch's tuft list and shape list (`grass_blades`), which
    /// its vertices are pulled from.
    pub shaped: Option<(Handle<ShaderBuffer>, Handle<ShaderBuffer>)>,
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
}

/// The binding of the bounce light's probe volume (`grass.wesl`'s `ddgi`).
const DDGI_BINDING: u32 = 8;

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
            rain_map_params: crate::rain::RAIN_MAP_PARAMS,
            relief: self.relief.clone(),
            leaf_maps: self.leaf_maps.clone(),
        }
    }
}

impl AsBindGroup for GrassMaterial {
    type Data = GrassKey;
    type Param = (
        <GrassBound as AsBindGroup>::Param,
        Option<SRes<crate::rt_gi::RtGiResources>>,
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
        if crate::ray_structures::available() {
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
        if crate::ray_structures::available() {
            let Some(rt_gi) = param.1.as_ref() else {
                return Err(AsBindGroupError::RetryNextUpdate);
            };
            entries.push(BindGroupEntry {
                binding: DDGI_BINDING,
                resource: rt_gi.volume().as_entire_binding(),
            });
        }
        let bind_group = device.create_bind_group(Self::label(), &layout, &entries);
        drop(entries);
        Ok(PreparedBindGroup {
            bindings: crate::material::owned_bindings(builder, shader_buffers),
            bind_group,
        })
    }

    fn bind_group_layout_entries(
        device: &RenderDevice,
        force_no_bindless: bool,
    ) -> Vec<BindGroupLayoutEntry> {
        let mut entries = GrassBound::bind_group_layout_entries(device, force_no_bindless);
        if crate::ray_structures::available() {
            entries.push(BindGroupLayoutEntry {
                binding: DDGI_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
        }
        entries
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
}

impl From<&GrassMaterial> for GrassKey {
    fn from(material: &GrassMaterial) -> GrassKey {
        GrassKey {
            motion: material.motion,
            vertex_lit: (material.params.shape.w as u32 & VERTEX_LIT) != 0,
            contact: material.contact,
            shaped: material.shaped.is_some(),
        }
    }
}

/// A patch's motion twin, a child of its patch.
#[derive(Component)]
pub struct GrassMotion;

impl Material for GrassMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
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
        crate::material::GRASS_AFTER_MESHES
    }

    /// Only the twins reach it: Bevy's prepass leaves the blended patches
    /// out.
    fn enable_prepass() -> bool {
        true
    }

    fn prepass_vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn prepass_fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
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
        let mut attrs = if shaped {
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
            vec![crate::grass_blades::SLOT.at_shader_location(0)]
        } else {
            vec![
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
                Mesh::ATTRIBUTE_UV_1.at_shader_location(2),
                SWAY.at_shader_location(3),
                BASE.at_shader_location(4),
            ]
        };
        // A warm-up stand-in remembered from before the attribute has none.
        if shaped {
            descriptor.vertex.shader_defs.push("GRASS_GROUND".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_GROUND".into());
            }
        } else if layout.0.contains(GROUND) {
            attrs.push(GROUND.at_shader_location(6));
            descriptor.vertex.shader_defs.push("GRASS_GROUND".into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("GRASS_GROUND".into());
            }
        }
        if key.bind_group_data.vertex_lit {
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
                if !prepass && crate::ray_structures::available() {
                    fragment.shader_defs.push("GRASS_BOUNCE".into());
                }
            }
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&attrs)?];
        descriptor.primitive.cull_mode = None;
        let hidden = key.bind_group_data.motion && !prepass;
        if !prepass {
            // The main pass's shader has two (the prepass's one).
            let entry = if hidden { "hidden" } else { "vertex" };
            descriptor.vertex.entry_point = Some(entry.into());
        }
        if let Some(fragment) = descriptor.fragment.as_mut()
            && !prepass
        {
            let overdraw = !hidden && crate::material::overdraw_debug() != 0;
            let blend = if overdraw {
                fragment.shader_defs.push("OVERDRAW_DEBUG".into());
                fragment.shader_defs.push(bevy::shader::ShaderDefVal::UInt(
                    "OVERDRAW_SCALE".into(),
                    crate::material::overdraw_scale(),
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
        // them.
        if let Some(fragment) = descriptor.fragment.as_mut()
            && prepass
            && fragment.shader_defs.contains(&"NORMAL_PREPASS".into())
            && let Some(Some(normal)) = fragment.targets.first_mut()
        {
            normal.write_mask = ColorWrites::empty();
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(if prepass {
                key.bind_group_data.contact
            } else {
                !hidden
            });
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

/// Each tuft's ground light: the self-illumination of the mesh drawn under
/// it, where that mesh has no lightmap. Such a mesh of a room is lit by its
/// self-illumination and the lights meant for static meshes
/// (`odyssey.wesl`), and the walkmesh the tufts grow on is often another
/// mesh with none. `drawn` are the meshes the floor is drawn with, the same
/// that `ground_lightmap` reads: the room's own meshes can differ from them,
/// and a tuft judged over another floor than its neighbour's took another
/// light, which showed as blocks where their cards cross. A tuft over a
/// lightmapped mesh, or over no mesh within `GROUND_REACH_M`, takes the
/// light of the nearest tuft over a mesh with none, or full light when no
/// tuft is. Where its patch lights it from the lightmap, the shader does
/// not read this light; where it does not, the tuft is lit as its
/// neighbours are, not at full light.
pub fn ground_light(
    ir: &asset_odyssey::model::ModelIr,
    drawn: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<[f32; 3]> {
    let own: Vec<Option<[f32; 3]>> = under_tufts(ir, drawn, origin, tufts)
        .into_iter()
        .map(|under| {
            under.and_then(|under| {
                let mesh = &drawn[under.mesh];
                mesh.lightmap.is_none().then_some(mesh.self_illum)
            })
        })
        .collect();
    let over: Vec<usize> = (0..tufts.len()).filter(|&i| own[i].is_some()).collect();
    (0..tufts.len())
        .map(|i| {
            own[i].unwrap_or_else(|| {
                let at = Vec3::from_array(tufts[i].position);
                over.iter()
                    .min_by(|&&a, &&b| {
                        let da = at.distance_squared(Vec3::from_array(tufts[a].position));
                        let db = at.distance_squared(Vec3::from_array(tufts[b].position));
                        da.total_cmp(&db)
                    })
                    .and_then(|&nearest| own[nearest])
                    .unwrap_or([1.0; 3])
            })
        })
        .collect()
}

/// The texture of the mesh drawn under each tuft (among `drawn`, meshes of
/// `ir`'s nodes) and the tuft's place on it, for the flora's pieces that
/// take the floor's colour (`flora::Kind::floor`). None over no mesh.
pub fn ground_texture(
    ir: &asset_odyssey::model::ModelIr,
    drawn: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<Option<(String, [f32; 2])>> {
    under_tufts(ir, drawn, origin, tufts)
        .into_iter()
        .map(|under| {
            let under = under?;
            let mesh = &drawn[under.mesh];
            let name = mesh.texture.as_deref()?.to_ascii_lowercase();
            if mesh.uv1.len() != mesh.positions.len() {
                return None;
            }
            let [a, b, c] = under
                .corners
                .map(|i| Vec2::from_array(mesh.uv1[i as usize]));
            Some((name, (a + (b - a) * under.u + (c - a) * under.v).to_array()))
        })
        .collect()
}

/// The place a tuft over a drawn mesh with no lightmap takes on the
/// patch's ground lightmap: off the map, so that the shader lights that
/// tuft as it lights a patch with no lightmap (`GROUND_UNLIT` in
/// `grass.wesl`), as KOTOR lights that mesh.
pub const GROUND_UNLIT: [f32; 2] = [-8.0, -8.0];

/// Whether a tuft's place on its patch's ground lightmap is `GROUND_UNLIT`.
pub fn is_ground_unlit(place: [f32; 2]) -> bool {
    place[0] < -4.0
}

/// The lightmap of the meshes drawn under the room's grass, and each tuft's
/// place on it, where the walkmesh the grass grows on has no lightmap but
/// a mesh drawn under it has one. A new lightmap of the room's replacement
/// (`replacement::new_lightmaps`) comes first, else the meshes' own, as
/// KOTOR's rooms carry them. Of those, the patch takes the lightmap that
/// the most tufts stand over. A tuft over a mesh with no lightmap takes
/// `GROUND_UNLIT`. A tuft over no mesh, or over a mesh with another
/// lightmap, takes the place of the nearest tuft that has one. `None` when
/// no tuft is over a lightmap.
pub fn ground_lightmap(
    ir: &asset_odyssey::model::ModelIr,
    drawn: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Option<(String, Vec<[f32; 2]>)> {
    let under = under_tufts(ir, drawn, origin, tufts);
    let is_any = |mesh: &asset_odyssey::model::MeshIr| {
        mesh.lightmap.is_some() && mesh.uv2.len() == mesh.positions.len()
    };
    let new = crate::replacement::new_lightmaps(ir, drawn);
    let is_new = |mesh: &asset_odyssey::model::MeshIr| {
        mesh.lightmap.as_deref().is_some_and(|name| {
            new.iter()
                .any(|known| known.name.eq_ignore_ascii_case(name))
        }) && mesh.uv2.len() == mesh.positions.len()
    };
    let found = lightmap_under(drawn, tufts, &under, is_new)
        .or_else(|| lightmap_under(drawn, tufts, &under, is_any));
    // A test (`KJK_GRASS_LIGHT_LOG`): how many of the patch's tufts stand
    // over each kind of mesh, and which lightmap the patch takes.
    if std::env::var_os("KJK_GRASS_LIGHT_LOG").is_some() {
        let mut over_none = 0;
        let mut over: std::collections::BTreeMap<String, usize> = Default::default();
        for under in under.iter() {
            let Some(under) = under else {
                over_none += 1;
                continue;
            };
            let mesh = &drawn[under.mesh];
            let key = format!(
                "{}/{}",
                mesh.texture.as_deref().unwrap_or("-"),
                mesh.lightmap.as_deref().unwrap_or("-")
            );
            *over.entry(key).or_default() += 1;
        }
        let unlit = found.as_ref().map_or(0, |(_, places)| {
            places.iter().filter(|p| is_ground_unlit(**p)).count()
        });
        bevy::log::info!(
            "grass light: room at {origin:?}, {} tufts, {over_none} over no mesh, over {over:?}, lightmap {:?}, {unlit} lit as unlit ground",
            tufts.len(),
            found.as_ref().map(|f| &f.0),
        );
    }
    found
}

/// The lightmap that `takes` the meshes under the most tufts, and each
/// tuft's place on it, as `ground_lightmap` gives them.
fn lightmap_under(
    drawn: &[asset_odyssey::model::MeshIr],
    tufts: &[Tuft],
    under: &[Option<Under>],
    takes: impl Fn(&asset_odyssey::model::MeshIr) -> bool,
) -> Option<(String, Vec<[f32; 2]>)> {
    let lightmap_of = |under: &Under| {
        let mesh = &drawn[under.mesh];
        takes(mesh)
            .then(|| mesh.lightmap.as_deref().map(str::to_ascii_lowercase))
            .flatten()
    };
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for under in under.iter().flatten() {
        if let Some(lightmap) = lightmap_of(under) {
            *counts.entry(lightmap).or_default() += 1;
        }
    }
    let name = counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?
        .0;
    let places: Vec<Option<[f32; 2]>> = under
        .iter()
        .map(|under| {
            let under = under.as_ref()?;
            let mesh = &drawn[under.mesh];
            if mesh.lightmap.is_none() {
                return Some(GROUND_UNLIT);
            }
            if lightmap_of(under).as_deref() != Some(name.as_str()) {
                return None;
            }
            let [a, b, c] = under
                .corners
                .map(|i| Vec2::from_array(mesh.uv2[i as usize]));
            Some((a + (b - a) * under.u + (c - a) * under.v).to_array())
        })
        .collect();
    let known: Vec<(Vec2, [f32; 2])> = (tufts.iter().zip(&places))
        .filter_map(|(tuft, place)| {
            Some((Vec2::new(tuft.position[0], tuft.position[1]), (*place)?))
        })
        .collect();
    let places = (tufts.iter().zip(places))
        .map(|(tuft, place)| {
            place.unwrap_or_else(|| {
                let at = Vec2::new(tuft.position[0], tuft.position[1]);
                (known.iter())
                    .min_by(|x, y| {
                        x.0.distance_squared(at)
                            .total_cmp(&y.0.distance_squared(at))
                    })
                    .map_or([0.0; 2], |nearest| nearest.1)
            })
        })
        .collect();
    Some((name, places))
}

/// The triangle of `meshes` drawn under a tuft: its mesh, its corners, and
/// the tuft's place on it.
struct Under {
    mesh: usize,
    corners: [u32; 3],
    u: f32,
    v: f32,
}

/// For each tuft, the triangle of `meshes` (meshes of `ir`'s nodes) whose
/// height under or over the tuft is the nearest, within `GROUND_REACH_M`.
fn under_tufts(
    ir: &asset_odyssey::model::ModelIr,
    meshes: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<Option<Under>> {
    const CELL_M: f32 = 2.0;
    const GROUND_REACH_M: f32 = 1.0;
    let rest = crate::scene::node_rest_transforms(&ir.nodes);
    let shift = Vec3::from_array(origin);
    let cell = |p: Vec2| ((p.x / CELL_M).floor() as i32, (p.y / CELL_M).floor() as i32);
    let mut triangles: Vec<([Vec3; 3], usize, [u32; 3])> = Vec::new();
    let mut grid: std::collections::HashMap<(i32, i32), Vec<u32>> = Default::default();
    for (number, mesh) in meshes.iter().enumerate() {
        if mesh.skinned || mesh.positions.is_empty() {
            continue;
        }
        let place = rest.get(mesh.node).copied().unwrap_or(Mat4::IDENTITY);
        for corners in mesh.indices.as_chunks::<3>().0 {
            let Some(points) = corners
                .iter()
                .map(|&i| mesh.positions.get(i as usize).copied())
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let points: [Vec3; 3] = std::array::from_fn(|k| {
                place.transform_point3(Vec3::from_array(points[k])) + shift
            });
            let low = points[0]
                .truncate()
                .min(points[1].truncate())
                .min(points[2].truncate());
            let high = points[0]
                .truncate()
                .max(points[1].truncate())
                .max(points[2].truncate());
            let (lx, ly) = cell(low);
            let (hx, hy) = cell(high);
            if (hx - lx) * (hy - ly) > 4096 {
                continue;
            }
            let index = triangles.len() as u32;
            triangles.push((points, number, *corners));
            for x in lx..=hx {
                for y in ly..=hy {
                    grid.entry((x, y)).or_default().push(index);
                }
            }
        }
    }
    tufts
        .iter()
        .map(|tuft| {
            let at = Vec3::from_array(tuft.position);
            let mut best: Option<(f32, Under)> = None;
            for &index in grid.get(&cell(at.truncate())).into_iter().flatten() {
                let ([a, b, c], mesh, corners) = triangles[index as usize];
                let (v0, v1, p) = ((b - a).truncate(), (c - a).truncate(), (at - a).truncate());
                let det = v0.x * v1.y - v1.x * v0.y;
                if det.abs() < 1e-8 {
                    continue;
                }
                let u = (p.x * v1.y - v1.x * p.y) / det;
                let v = (v0.x * p.y - p.x * v0.y) / det;
                if u < -1e-4 || v < -1e-4 || u + v > 1.0001 {
                    continue;
                }
                let gap = (a.z + u * (b.z - a.z) + v * (c.z - a.z) - at.z).abs();
                if gap < GROUND_REACH_M && best.as_ref().is_none_or(|(g, _)| gap < *g) {
                    best = Some((
                        gap,
                        Under {
                            mesh,
                            corners,
                            u,
                            v,
                        },
                    ));
                }
            }
            best.map(|(_, under)| under)
        })
        .collect()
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
        return crate::grass_blades::light_way_bits([0.0; 3]);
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
        return crate::grass_blades::light_way_bits([0.0; 3]);
    }
    let share = (way.length() / (2.0 * mean)).clamp(0.0, 1.0);
    crate::grass_blades::light_way_bits((way.normalize() * share).to_array())
}

/// Linear HDR irradiance for a tuft in a room without a lightmap, sampled from
/// `AreaProbes` (or room ambient fallback when no probe is near).
fn unlightmapped_tuft_color(loaded: &LoadedScene, room: usize, at: [f32; 3]) -> [f32; 4] {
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
                crate::light_probes::ProbeSample {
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
            if let Some(sun) = loaded.probes.sun {
                sun_direct += sun.colour * (sample.sun * sun.way.y.max(0.0));
            }
            if let Some((way, col)) = loaded.probes.sun2 {
                sun_direct += col * (sample.sun2 * way.y.max(0.0));
            }
            indirect + sun_direct
        }
        Some(sample) => {
            let gain = if loaded.baked {
                crate::stored_fill::GAIN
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
    let wind = Vec2::ONE.normalize() * grass.wind;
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
        wind: wind.extend(0.0).extend(0.0),
        flash_at: Vec4::ZERO,
        flash_colour: Vec4::ZERO,
        origin: Vec3::from_array(origin).extend(1.0),
    }
}

/// The plant (an index of the flora's kinds, or `flora::NONE`) of each
/// shaped tuft of each patch, by its layer's rules
/// (`flora::Layer::choose`). A tuft's light is the light under it, ranked
/// among the tufts the layers grow on the walkmesh: 0 the darkest, 1 the
/// brightest. A tuft beside the walkmesh takes the rank its light would
/// have among them. A plant above the hip (`flora::HIP_M`) is left out
/// within its layer's `clear_m` of a path, a door or a trigger zone.
fn choose_plants(
    textures: &std::collections::BTreeMap<String, asset_odyssey::texture::TextureIr>,
    grass: &SceneGrass,
    flora: &crate::flora::Flora,
) -> Vec<Option<Vec<u8>>> {
    let beside = |layer: u8| {
        flora
            .layers
            .get(usize::from(layer))
            .is_some_and(|l| matches!(l.ground, crate::flora::Ground::Beside { .. }))
    };
    let lights: Vec<Vec<f32>> = grass
        .patches
        .iter()
        .map(|patch| {
            let Some(blades) = &patch.blades else {
                return Vec::new();
            };
            let map = patch
                .lightmap
                .as_ref()
                .or(patch.ground_lightmap.as_ref())
                .and_then(|name| textures.get(name));
            blades
                .tufts
                .iter()
                .enumerate()
                .map(|(i, tuft)| {
                    map.filter(|_| !is_ground_unlit(tuft.lightmap_uv))
                        .and_then(|map| crate::grass_blades::light_at(map, tuft.lightmap_uv))
                        .unwrap_or_else(|| {
                            let g = blades.ground.get(i).copied().unwrap_or([1.0; 3]);
                            0.299 * g[0] + 0.587 * g[1] + 0.114 * g[2]
                        })
                })
                .collect()
        })
        .collect();
    // The ranks among the tufts on the walkmesh, in the patches' order.
    let mut on_walk = Vec::new();
    for (patch, light) in grass.patches.iter().zip(&lights) {
        if let Some(blades) = &patch.blades {
            on_walk.extend(
                light
                    .iter()
                    .zip(&blades.layer)
                    .filter(|(_, layer)| !beside(**layer))
                    .map(|(l, _)| *l),
            );
        }
    }
    let ranks = crate::grass_blades::ranked(&on_walk);
    let mut sorted = on_walk.clone();
    sorted.sort_by(f32::total_cmp);
    let rank_of = |light: f32| {
        let below = sorted.partition_point(|x| *x < light);
        below as f32 / sorted.len().saturating_sub(1).max(1) as f32
    };
    let mut at = 0;
    let chosen: Vec<Option<Vec<u8>>> = grass
        .patches
        .iter()
        .zip(&lights)
        .map(|(patch, light)| {
            let blades = patch.blades.as_ref()?;
            Some(
                (0..blades.tufts.len())
                    .map(|i| {
                        let layer_index = blades.layer[i];
                        let rank = if beside(layer_index) {
                            rank_of(light[i])
                        } else {
                            at += 1;
                            ranks[at - 1]
                        };
                        let layer = &flora.layers[usize::from(layer_index)];
                        let f = blades.fields.get(i).copied();
                        let Some(f) = f else {
                            return crate::flora::NONE;
                        };
                        let tuft = &blades.tufts[i];
                        let kind = layer.choose(&crate::flora::Place {
                            measures: [
                                f.water, f.obstacle, f.path, f.up, rank, f.walk, f.gate, f.track,
                            ],
                            at: tuft.position,
                            barred: f.submerged || (beside(layer_index) && f.over_walk),
                        });
                        if kind != crate::flora::NONE
                            && layer.clear_m > 0.0
                            && flora.top_m(kind, tuft.size) > crate::flora::HIP_M
                            && f.path.min(f.gate) < layer.clear_m
                        {
                            return crate::flora::NONE;
                        }
                        kind
                    })
                    .collect(),
            )
        })
        .collect();
    // A test (`KJK_FLORA_LOG`): where every plant of the layers that cast
    // grows, and how many plants each layer grows.
    if std::env::var_os("KJK_FLORA_LOG").is_some() {
        let mut counts = vec![0usize; flora.layers.len()];
        for (patch, kinds) in grass.patches.iter().zip(&chosen) {
            let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
                continue;
            };
            for (i, tuft) in blades.tufts.iter().enumerate() {
                if kinds[i] == crate::flora::NONE {
                    continue;
                }
                let layer = usize::from(blades.layer[i]);
                counts[layer] += 1;
                if flora.layers[layer].shadows {
                    let [x, y, z] = tuft.position;
                    info!(
                        "flora plant {} {} {x:.2} {y:.2} {z:.2} {:.2}",
                        flora.layers[layer].name,
                        flora.kinds[usize::from(kinds[i])].name,
                        flora.top_m(kinds[i], tuft.size)
                    );
                }
            }
        }
        for (layer, count) in flora.layers.iter().zip(counts) {
            info!("flora layer {} grows {count} plants", layer.name);
        }
    }
    if std::env::var_os("KJK_GRASS_SHOWCASE").is_some() {
        let (mut medium, mut ground) = (Vec::new(), Vec::new());
        for ((patch, kinds), light) in grass.patches.iter().zip(&chosen).zip(&lights) {
            let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
                continue;
            };
            for (i, tuft) in blades.tufts.iter().enumerate() {
                if blades.layer[i] == 0 {
                    ground.push(tuft.position);
                } else if let Some(kind) = flora.kinds.get(usize::from(kinds[i])) {
                    medium.push((tuft.position, kind.cell as u8, rank_of(light[i])));
                }
            }
        }
        crate::grass_blades::log_showcase(&grass.texture, &medium, &ground);
    }
    chosen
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
        crate::material::env_enabled("KJK_GRASS_CHUNKS").then(|| {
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
    *ON.get_or_init(|| crate::material::env_enabled("KJK_GRASS_MIPS"))
}

/// The grass texture as a lighting mode draws it. Classic lighting draws the
/// stock texture. Enhanced lighting draws it with its mip levels' alpha
/// scaled up (`coverage_mips`), so far blades stay as thick as near ones.
/// A texture whose encoding cannot be rescaled (DXT1) is drawn as stored.
fn grass_art(art: &asset_odyssey::texture::TextureIr, enhanced: bool) -> Image {
    if !(enhanced && coverage_mips() && art.can_rescale_alpha_mips()) {
        return scene::image(art);
    }
    scene::image(&scene::rescaled_cutout_ir(art, ALPHA_TEST))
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
/// its tufts is within `FAR_M`, where the shader has faded them out. A
/// chunk farther away than that is not drawn (`VisibilityRange`), which
/// leaves the picture as it was.
fn chunk_range(bounds: &Aabb) -> VisibilityRange {
    let end = FAR_M + Vec3::from(bounds.half_extents).length();
    VisibilityRange {
        start_margin: 0.0..0.0,
        end_margin: end..end,
        use_aabb: true,
    }
}

/// The grass under the new scene's root: under Classic lighting one entity
/// per room patch, as before, and under Enhanced lighting one per square of
/// each patch (`chunks`). A change between the two lighting kinds spawns
/// the grass again, with the texture that kind draws (`grass_art`). An
/// area's shaped grass (`grass_blades`) is one entity per patch and per
/// kind of layer, those that cast shadows and those that do not.
#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    culling: Res<Culling>,
    display: Option<Res<Display>>,
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    roots: Query<Entity, With<SceneRoot>>,
    old: Query<Entity, With<GrassOf>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    contact: Res<GrassContact>,
    redraw: Res<FloraRedraw>,
    mut spawned_enhanced: Local<Option<bool>>,
) {
    let Some(scene) = scene else { return };
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    if !scene.is_changed() && !redraw.is_changed() && *spawned_enhanced == Some(enhanced) {
        return;
    }
    *spawned_enhanced = Some(enhanced);
    for patch in &old {
        commands.entity(patch).try_despawn();
    }
    let loaded = &scene.0;
    let (Some(grass), Ok(root)) = (&loaded.grass, roots.single()) else {
        return;
    };
    // A texture that did not decode draws nothing rather than white quads.
    let Some(art) = loaded.textures.get(&grass.texture) else {
        return;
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
    let mut floor_colours = crate::grass_blades::FloorColours::default();
    // A test (`KJK_FLORA_LOG`): each group's draws, plants and triangles.
    let mut drawn_counts = vec![(0usize, 0usize, 0usize); groups.len()];
    let art = images.add(grass_art(art, enhanced));
    let side = chunk_side().filter(|_| enhanced);
    let grass_on = display.is_none_or(|display| display.grass);
    let mut lightmaps = std::collections::BTreeMap::new();
    for (patch_index, patch) in grass.patches.iter().enumerate() {
        let initial_visibility = if grass_on && culling.shows(patch.room) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let ground_name = patch
            .ground_lightmap
            .as_ref()
            .filter(|name| patch.lightmap.is_none() && loaded.textures.contains_key(name.as_str()));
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
        let colors: Option<Vec<[f32; 4]>> = vertex_lit.then(|| {
            patch
                .tufts
                .iter()
                .map(|tuft| unlightmapped_tuft_color(loaded, patch.room, tuft.position))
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
            probes: crate::light_probes::AREA_PROBES,
            lights: crate::material::AREA_LIGHTS,
            motion: false,
            contact: contact.0,
            shaped: None,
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
                                && kinds.is_none_or(|k| k.get(*i) != Some(&crate::flora::NONE))
                        })
                        .collect();
                    if kept.is_empty() {
                        continue;
                    }
                    let tufts: Vec<_> = kept.iter().map(|i| blades.tufts[*i]).collect();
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
                            .map(|tuft| unlightmapped_tuft_color(loaded, patch.room, tuft.position))
                            .collect()
                    });
                    let light_ways: Vec<u32> = tufts
                        .iter()
                        .map(|tuft| probe_light_way(loaded, patch.room, tuft.position))
                        .collect();
                    let tuft_list = buffers.add(ShaderBuffer::new(
                        shapes.tuft_bytes(
                            &tufts,
                            &ground,
                            blade_colors.as_deref(),
                            drawn.as_deref(),
                            tuft_floor.as_deref(),
                            Some(&light_ways),
                        ),
                        RenderAssetUsages::RENDER_WORLD,
                    ));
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
                    drawn_counts[group].0 += 1;
                    drawn_counts[group].1 += tufts.len();
                    drawn_counts[group].2 += tufts.len() * shapes.vertices / 3;
                    let mut entity = commands.spawn((
                        GrassOf(patch.room),
                        GrassShaped,
                        Mesh3d(meshes.add(crate::grass_blades::blank_mesh(
                            tufts.len() * shapes.vertices,
                        ))),
                        MeshMaterial3d(materials.add(shaped)),
                        bounds(&tufts, wide, grass.wind),
                        Transform::IDENTITY,
                        Visibility::Hidden,
                    ));
                    if !casting {
                        entity.insert(bevy::light::NotShadowCaster);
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
                .spawn(patch_bundle(
                    patch.room,
                    (&patch.tufts, &patch.ground),
                    colors.as_deref(),
                    grass,
                    initial_visibility,
                    (&mut meshes, &material),
                ))
                .id();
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
            let range = chunk_range(&bundle.3);
            let entity = commands.spawn((bundle, range)).id();
            commands.entity(root).add_child(entity);
        }
    }
    info!(
        "flora timing: spawned {} ms (spawn, entities and buffers)",
        clock.elapsed().as_millis()
    );
    if std::env::var_os("KJK_FLORA_LOG").is_some() {
        for (group, (draws, plants, triangles)) in drawn_counts.iter().enumerate() {
            let names: Vec<&str> = flora.map_or_else(Vec::new, |f| {
                f.kinds
                    .iter()
                    .zip(group_of.iter())
                    .filter(|(_, g)| **g == group)
                    .map(|(k, _)| k.name.as_str())
                    .collect()
            });
            info!(
                "flora group {group} {names:?}: {draws} draws, {plants} plants, {triangles} triangles"
            );
        }
    }
}

/// What drawing the flora needs apart from the entities: the shapes of
/// each group of kinds, each layer's slots, the kind chosen for every tuft,
/// and each plant's group. It is made from the textures, the grass and its
/// flora alone, so it can be made in the background (`prepare`).
pub struct PreparedFlora {
    groups: Vec<crate::grass_blades::Shapes>,
    group_of: Vec<usize>,
    flora_kinds: Vec<Option<Vec<u8>>>,
    slots: Vec<Vec<u8>>,
    /// Each group's own picture and its list of shapes, as drawn.
    group_images: Vec<Option<Image>>,
    group_bytes: Vec<Vec<u8>>,
    /// Each group's relief of its leaves (`grass_blades::Shapes::relief`).
    group_reliefs: Vec<Option<Image>>,
    /// Each group's maps of its leaves (`grass_blades::Shapes::maps`).
    group_maps: Vec<Option<Image>>,
}

/// A `PreparedFlora` that a `SceneGrass` carries. Two are equal when they
/// are the same one.
#[derive(Clone)]
pub struct Prepared(pub std::sync::Arc<PreparedFlora>);

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Prepared({} groups)", self.0.groups.len())
    }
}

impl PartialEq for Prepared {
    fn eq(&self, other: &Prepared) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Where the plants of `grass`'s flora stand (game space, seen from above),
/// from the kinds `prepared` chose: every plant of a layer above the first,
/// the one that carpets the ground.
pub fn standing_plants(grass: &SceneGrass, prepared: &PreparedFlora) -> Vec<Vec2> {
    let mut out = Vec::new();
    for (patch, kinds) in grass.patches.iter().zip(&prepared.flora_kinds) {
        let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
            continue;
        };
        for (i, tuft) in blades.tufts.iter().enumerate() {
            if blades.layer[i] > 0 && kinds[i] != crate::flora::NONE {
                out.push(Vec2::new(tuft.position[0], tuft.position[1]));
            }
        }
    }
    out
}

/// The shapes and the chosen kinds of `grass`'s flora, using `textures` for
/// the grass texture and the lightmaps.
pub fn prepare(
    textures: &std::collections::BTreeMap<String, asset_odyssey::texture::TextureIr>,
    grass: &SceneGrass,
) -> PreparedFlora {
    let empty = PreparedFlora {
        groups: Vec::new(),
        group_of: Vec::new(),
        flora_kinds: Vec::new(),
        slots: Vec::new(),
        group_images: Vec::new(),
        group_bytes: Vec::new(),
        group_reliefs: Vec::new(),
        group_maps: Vec::new(),
    };
    // A texture that did not decode draws nothing rather than white quads.
    let Some(art) = textures.get(&grass.texture) else {
        return empty;
    };
    // The area's flora (`flora`) draws its layers from its sheet; without
    // a file, a prototype shape may be asked for, for a test.
    let flora = grass.flora.as_ref();
    let clock = std::time::Instant::now();
    let (shapes, slots) = match flora {
        Some(flora) => match crate::grass_blades::Shapes::flora(flora, art, grass.quad_size) {
            Some(shapes) => {
                let (shapes, slots) = shapes.with_layers(flora, grass.quad_size);
                (Some(shapes), slots)
            }
            None => {
                warn!("flora: the sheet {} does not read", flora.sheet.display());
                (None, Vec::new())
            }
        },
        None => (
            crate::grass_blades::shape()
                .filter(|_| crate::grass_blades::density().is_some())
                .and_then(|shape| crate::grass_blades::Shapes::new(shape, art)),
            Vec::new(),
        ),
    };
    info!("flora timing: shapes {} ms", clock.elapsed().as_millis());
    // The flora's plants follow the ground (`flora::Layer::choose`): the
    // light under each tuft, ranked across the area, and its fields.
    let flora_kinds: Vec<Option<Vec<u8>>> = match (flora, &shapes) {
        (Some(flora), Some(_)) => choose_plants(textures, grass, flora),
        _ => Vec::new(),
    };
    info!(
        "flora timing: choose {} ms (cumulative)",
        clock.elapsed().as_millis()
    );
    // Each group of the flora's kinds (`grass_blades::Shapes::split`) is
    // drawn apart: the sheet's cards, and each kind that is a real mesh or
    // blades, with its own shapes and picture.
    let group_of: Vec<usize> = match (flora, &shapes) {
        (Some(flora), Some(shapes)) => (0..flora.kinds.len())
            .map(|plant| shapes.group_of(plant as u8))
            .collect(),
        _ => Vec::new(),
    };
    let groups: Vec<crate::grass_blades::Shapes> =
        shapes.map_or_else(Vec::new, |shapes| shapes.split());
    let group_images = groups
        .iter()
        .map(|shapes| shapes.art.as_ref().map(scene::image))
        .collect();
    let group_bytes = groups.iter().map(|shapes| shapes.bytes()).collect();
    let group_reliefs = groups
        .iter()
        .map(|shapes| shapes.relief.as_ref().map(scene::image))
        .collect();
    let group_maps = groups
        .iter()
        .map(|shapes| shapes.maps.as_ref().map(scene::image))
        .collect();
    info!(
        "flora timing: pictures and lists {} ms (cumulative)",
        clock.elapsed().as_millis()
    );
    PreparedFlora {
        groups,
        group_of,
        flora_kinds,
        slots,
        group_images,
        group_bytes,
        group_reliefs,
        group_maps,
    }
}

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
) -> (
    GrassOf,
    Mesh3d,
    MeshMaterial3d<GrassMaterial>,
    Aabb,
    NoAutoAabb,
    Transform,
    Visibility,
    bevy::light::NotShadowCaster,
) {
    (
        GrassOf(room),
        Mesh3d(meshes.add(patch_mesh(tufts, ground, colors, grass.quad_size))),
        MeshMaterial3d(material.clone()),
        bounds(tufts, grass.quad_size, grass.wind),
        NoAutoAabb,
        Transform::IDENTITY,
        visibility,
        bevy::light::NotShadowCaster,
    )
}

/// Each room's grass shown when the room is (and the option is on: while
/// it is off `option` keeps every patch hidden), and the grass in the dump.
#[allow(clippy::type_complexity)]
fn show(
    scene: Option<Res<SceneContent>>,
    culling: Res<Culling>,
    display: Option<Res<Display>>,
    mut patches: Query<(
        &GrassOf,
        Has<GrassShaped>,
        &mut Visibility,
        &GlobalTransform,
        &Aabb,
        Option<&VisibilityRange>,
    )>,
    cameras: Query<&GlobalTransform, With<scene::FlyCamera>>,
    contact: Res<GrassContact>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    let Some(scene) = scene else { return };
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
    if dump_due.0
        && let Some(grass) = &scene.0.grass
    {
        let art = scene.0.textures.get(&grass.texture);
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
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    cameras: Query<
        (),
        (
            With<MotionVectorPrepass>,
            crate::lifecycle_view::SceneCamera,
        ),
    >,
    mut contact: ResMut<GrassContact>,
    patches: Query<&MeshMaterial3d<GrassMaterial>, (With<GrassOf>, Without<GrassShaped>)>,
    shaped: Query<(), With<GrassShaped>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let wanted = lighting.is_some_and(|lighting| lighting.enhanced())
        && visual.contact_shadows
        && crate::material::contact_shadows_enabled()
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
            GrassMotion,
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

/// The sway's clock, written to `CLOCK` each frame it moves on, with its
/// reading the frame before. Nothing is written in an area without grass,
/// nor while the clock stands still.
#[allow(clippy::too_many_arguments)]
fn blow(
    patches: Query<(), With<GrassOf>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (time, held): (Res<Time>, Res<AnimationTime>),
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    cameras: Query<&Msaa, crate::lifecycle_view::SceneCamera>,
    eyes: Query<(&Camera, &GlobalTransform), crate::lifecycle_view::SceneCamera>,
    (contact, frame): (Res<GrassContact>, Res<bevy::diagnostic::FrameCount>),
    character: Option<Res<crate::scene::ControlledAt>>,
    mut written: Local<[Vec4; 3]>,
) {
    if patches.is_empty() {
        return;
    }
    let seconds = scene::animation_seconds(&time, &held);
    let linear = if crate::rolloff::linear_main_active(lighting.as_deref(), &cameras) {
        1.0
    } else {
        0.0
    };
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
        .map(|feet| Vec3::new(feet.x, feet.z + CHEST_M, -feet.y));
    let clock = [
        now,
        eye.map_or(Vec4::ZERO, |e| e.extend(1.0)),
        chest.map_or(Vec4::ZERO, |c| c.extend(CAMERA_FADE_M)),
    ];
    if clock != *written
        && let Some(mut buffer) = buffers.get_mut(&CLOCK)
    {
        crate::shader_data::set(&mut buffer, &clock);
        *written = clock;
    }
}

/// The main character's chest stands this high over its feet (metres).
const CHEST_M: f32 = 1.1;
/// Plants that fade for the main character (`flora::Layer::camera_fade`)
/// fade within this many metres of the line from the camera to its chest.
const CAMERA_FADE_M: f32 = 0.9;

/// The option: the setting reads back, and the option system only shows
/// and hides (the same entity, whatever the option does).
#[cfg(feature = "probes")]
fn option_probes() -> Checks {
    let mut settings = crate::settings::Settings::defaults();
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

    use crate::viewer;
    let discovery = crate::discover();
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
        ("grass_mips_use_040_cutoff_and_restore_classic", art_probe()),
    ]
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
            probes: crate::light_probes::AREA_PROBES,
            lights: crate::material::AREA_LIGHTS,
            motion: false,
            contact: false,
            shaped: None,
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
    let range = chunk_range(&wanted);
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
        let range = chunk_range(&bounds);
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
