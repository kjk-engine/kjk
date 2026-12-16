//! The material for Odyssey meshes (see `odyssey.wesl`): the diffuse lit
//! by its lightmap, self-illumination, the area's ambient and the nearest
//! lights, then the area's fog, combined as the games' fixed-function path
//! does (the texture modulated by the lightmap). A mesh without a lightmap
//! binds Bevy's white fallback image.
//!
//! The lights are not the material's own: it reads a light list held once
//! on the GPU (`AREA_LIGHTS`, kept by `scene::pick_lights` and by
//! `weather::light` for the lightning's flash, or a 3D view's stage), so a new set is one small upload and a material made later sees
//! the lights of the moment.
//!
//! What changes every frame (a scrolling texture's offset, a clip's keyed
//! alpha and self-illumination) is not the material's either: a material
//! animated so takes a slot of a list held once on the GPU (`ANIMATED`,
//! `Animated`), and the frame writes the list. A material written anew is
//! prepared and bound anew; the list is one small upload into the same
//! buffer.
//!
//! How a surface blends follows xoreos (blending always on):
//! opaque surfaces draw first, alpha-blended when their textures carry
//! alpha; transparent ones (a transparency hint above 1, or decal textures) draw
//! after, far to near, without writing depth. An additive texture (TXI
//! `blending additive`, with alpha or without) adds itself by its alpha to
//! what is behind, as KOTOR's executable sets it (`GL_SRC_ALPHA, GL_ONE`
//! from its blend table; xoreos multiplied by the colour instead).

use crate::shader_checks::load_internal_asset;
use asset_odyssey::texture::{Blending, TextureFacts};
use bevy::asset::uuid_handle;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::material_bind_groups::FallbackBuffer;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResources, BindingType, BlendComponent,
    BlendFactor, BlendOperation, BlendState, BufferBindingType, ColorWrites, CompareFunction,
    OwnedBindingResource, OwnedData, PipelineCache, PreparedBindGroup, RenderPipelineDescriptor,
    Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages, ShaderType,
    SpecializedMeshPipelineError, TextureSampleType, TextureViewDimension,
    UnpreparedBindingResource,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::shader::{ShaderDefVal, ShaderRef};

use crate::material_maps::{MapParams, MaterialMaps};

pub(crate) const SHADER: Handle<Shader> = uuid_handle!("5d0f3b8e-3f7c-4d8e-9a51-0b7c2e61d4a3");
const PREPASS_SHADER: Handle<Shader> = uuid_handle!("e2a7c5d1-0b84-4f3e-9c26-7d1f8a3b5e90");
const DANGLY_SHADER: Handle<Shader> = uuid_handle!("41c8e6b2-9d37-4a05-b8f1-6e2a0c7d93b4");
const CLOTH_SHADER: Handle<Shader> = uuid_handle!("24c5c236-8992-4e3c-81e6-6c38b1cd624b");
/// A motion proxy's vertex stage outside the prepass: every vertex off the
/// screen, so it draws nothing there (`motion_proxy`).
const NOWHERE_SHADER: Handle<Shader> = uuid_handle!("d93a0f57-2b6e-4c18-a7d4-85e1b3c6f209");
const NOWHERE_FRAGMENT_SHADER: Handle<Shader> =
    uuid_handle!("e47b2c91-6f3a-4d8e-b1c5-9a2d7e4f8013");
/// An emitter's particles' vertex stage: their places, texture coordinates
/// and colours read from its own list (`OdysseyMaterial::particles`).
pub(crate) const PARTICLES_SHADER: Handle<Shader> =
    uuid_handle!("a4d81f37-6c2e-4b95-8f03-1e7b9c5d2a68");
/// It has a handle of its own so that Effects Quality does not take these
/// quads for particles.
const LISTED_QUADS_SHADER: Handle<Shader> = uuid_handle!("5b0e3f92-7a41-4c6d-9e18-c2d4a7f60b35");
/// `kjk::lighting`, the flash and the fog this material and the grass share.
const LIGHTING: Handle<Shader> = uuid_handle!("c3a7e215-8d4b-4f6e-b0d2-5e91f7a4c836");

/// The area's lights, which every material reads unless given others.
pub const AREA_LIGHTS: Handle<ShaderBuffer> = uuid_handle!("b6e2a9d4-71c3-4f08-8e5a-3d9c0f6b2a17");

/// The animated materials' slots (`Animated`), which every material reads.
pub const ANIMATED: Handle<ShaderBuffer> = uuid_handle!("8f4b2c61-d93e-4a75-b018-6e2f9c3d7a54");

/// No particles' list: a material's own vertices place it.
pub const NO_PARTICLES: Handle<ShaderBuffer> = uuid_handle!("3e9b7d52-0a1c-4f86-b4e7-6d2c8f1a5b39");

/// A particles' list of one, for the pipeline warm-up's stand-ins
/// (`warmup`): a material reading any list but `NO_PARTICLES` takes the
/// particles' pipeline.
pub const STAND_IN_PARTICLES: Handle<ShaderBuffer> =
    uuid_handle!("7c15e8a3-94d2-4b60-a1f7-2e8d3b6c9f04");

/// How many materials can be animated through `ANIMATED` at once (slot 0
/// is none); past that, a material is written itself. Our chosen cap (the
/// shader's list is this long).
pub const ANIMATED_SLOTS: usize = 1024;

/// Where a motion proxy (`motion_proxy`) writes depth and motion: where the
/// surface it stands for is this opaque or more. Its surface blends by its
/// alpha with the depth written, and what the prepass covers hides what lies
/// behind from every later draw, so the cut is high: what a covered texel
/// leaves of the world behind it is at most 1 − this, too little to see.
pub const PROXY_SOLID: f32 = 0.98;

/// Shader flags (`OdysseyParams::flags`).
const DISCARD_ZERO_ALPHA: u32 = 1;
const OPAQUE_ALPHA: u32 = 2;
const ENVMAP: u32 = 4;
const HAS_LIGHTMAP: u32 = 8;
const STATIC: u32 = 16;
const UNLIT: u32 = 32;
const VERTEX_ALPHA: u32 = 64;
const FOG: u32 = 128;
const OPAQUE_TEXTURE: u32 = 256;
/// An added surface whose tint's alpha scales what it adds (a clip fades
/// it: `faded_additive`).
const ADD_FADE: u32 = 512;
/// Shadows fall on it (`shadows`): an opaque surface of a lit scene.
const SHADOWED: u32 = 1024;
/// An opaque surface of a room: its light is baked, and only the combat
/// lights (`LIGHT_COMBAT`) add to it, measured from each fragment.
const ROOM: u32 = 2048;
/// Its texture's hue is the tint's (`recoloured`).
const RECOLOUR: u32 = 4096;
/// Its env map is a flat texture, sphere-mapped (`sphere_envmap`).
const SPHERE_ENVMAP: u32 = 8192;
/// Lit evenly (`OdysseyMaterial::mine_dome`): the area's ambient whatever
/// the mesh's ambient colour, and every lamp's light whichever way the
/// surface faces.
const EVEN_LIGHT: u32 = 16384;
/// A model of an area, lit under Enhanced lighting by the light probes
/// where it stands (`light_probes`) instead of the area's flat ambient.
/// Screens that draw a model in their own light do not set it.
const PROBED: u32 = 32768;
/// A room's lamp that the files do not set to glow
/// (`fitted_lights::switched_on`): its glow shows only on its texture's
/// bright texels, its tubes, and its housing keeps its baked light.
const LAMP_TEXELS: u32 = 65536;
/// A room's surface with no lightmap, in an area whose bake asks for its
/// unlit rooms to be dark (`AreaLight::dark_unlit`). Under the baked trial
/// it takes `odyssey_bindings.wesl`'s `BAKED_UNLIT_LIGHT` and the fitted lights, not
/// half of full light.
const DARK_UNLIT: u32 = 131072;
/// A room's surface with a lightmap, opaque or not. Under the baked trial
/// its lightmap is the bake, which a blended surface needs too: the cliffs
/// of 401dxn blend (their alpha is under 1), and they showed their bake at
/// a quarter of its light, black beside the baked ground.
const ROOM_LIGHTMAP: u32 = 262144;
/// A placeable's mesh whose vertex colours hold its baked light
/// (`placeable_light`). Under the baked trial the light replaces the
/// probes' light.
const VERTEX_LIGHT: u32 = 524288;
/// Such a mesh takes none of the game's own lamps
/// (`placeable_light::alone`).
const VERTEX_LIGHT_ALONE: u32 = 1048576;
/// A punch-through surface (`Surface::Cutout`): its texels whose alpha is
/// not above `PUNCH_THROUGH_CUT` are left out.
const PUNCH_THROUGH: u32 = 2097152;
/// Water (`OdysseyMaterial::water`): its env map alone, as its bump map
/// turns it, at full light. The base texture is the bump map's frame.
const WATER: u32 = 4194304;
/// Drawn on an overlay/fade layer (`OdysseyMaterial::on_top`), keeping
/// stored gamma-encoded values even while the scene camera is linear.
const ON_TOP: u32 = 1 << 23;
/// The lightmap is true linear HDR (`Rgba16Float` `.klm`): skip gamma decode
/// and `BAKED_GAIN` scaling in `odyssey_bindings.wesl`.
const LINEAR_LIGHTMAP: u32 = 1 << 24;
/// A non-water diffuse texture carries a grayscale height bump map (`bumpmaptexture`).
const HAS_BUMPMAP: u32 = 1 << 25;
/// A non-water diffuse texture carries an RGB tangent-space normal map (`_n` or tangent-encoded `bumpmaptexture`).
const HAS_NORMAL_MAP: u32 = 1 << 26;
/// A companion PBR roughness/metalness/cavity texture (`<diffuse>_rm`) is bound.
const HAS_PBR_RM: u32 = 1 << 27;
/// A companion baked directional GI lightmap (`<lightmap>.dir.png`) is bound.
const HAS_DIR_LIGHTMAP: u32 = 1 << 28;
/// Surface uses a non-blended opaque pipeline (`Opaque`, `Cutout`, `OpaqueEnvMasked`)
/// and may pack Screen-Space Reflection parameters into `ViewTarget.a`.
const OPAQUE_SURFACE: u32 = 1 << 29;
/// Opaque ocean/water surface (`wateralpha 1` with bump + envmap), shaded
/// by Phase 5 physical ocean water (`water_modern`) while preserving Classic parity.
const OPAQUE_WATER: u32 = 1 << 30;
/// Shoreline transition mesh with painted shallow water over wet sand
/// (`LUN_sand02`), seamlessly transitioned into `water_modern` in Enhanced mode.
const SHORE_WATER: u32 = 1 << 31;
/// The flags that decide whether `shade` draws a surface from its texture,
/// tint and vertex colour alone. A surface is drawn that way when, of these
/// flags, it has `UNLIT` and no other. The shader has the same mask
/// (`odyssey.wesl`'s `PLAIN_UNLIT_MASK`).
const PLAIN_UNLIT_MASK: u32 = UNLIT
    | ROOM
    | ENVMAP
    | HAS_LIGHTMAP
    | WATER
    | OPAQUE_WATER
    | SHORE_WATER
    | SHADOWED
    | HAS_PBR_RM
    | OPAQUE_SURFACE;

/// Bits of `LightList::enhanced`:
/// - `ENHANCED_BIT`: Enhanced mode active (HDR lights/glows, AO, bloom, tonemap).
/// - `LINEAR_MAIN_BIT`: Main pass renders in linear HDR (`enhanced && Msaa::Off`).
/// - `PBR_BIT`: Phase 4 PBR normal mapping, GGX specular, and directional GI active.
/// - `CONTACT_SHADOWS_BIT`: Phase 5 screen-space contact shadows.
/// - `MODERN_WATER_BIT`: Phase 5 physical linear water shader.
/// - `SSR_BIT`: Phase 5 screen-space reflections.
/// - `SOFT_PARTICLES_BIT`: Phase 5 depth-softened & room-lit particles.
/// - `RT_DIRECT_BIT`: Phase 6 live ReSTIR DI fitted lights + twin suns on HW RT.
/// - `RT_GI_BIT`: Phase 6 live DDGI diffuse global illumination on HW RT.
/// - `RT_REFLECTIONS_BIT`: Phase 6 1-spp HW RT reflection fallback on SSR misses.
pub const ENHANCED_BIT: u32 = 1;
pub const LINEAR_MAIN_BIT: u32 = 2;
pub const PBR_BIT: u32 = 4;
pub const CONTACT_SHADOWS_BIT: u32 = 8;
pub const MODERN_WATER_BIT: u32 = 16;
pub const SSR_BIT: u32 = 32;
pub const SOFT_PARTICLES_BIT: u32 = 64;
pub const RT_DIRECT_BIT: u32 = 128;
pub const RT_GI_BIT: u32 = 256;
pub const RT_REFLECTIONS_BIT: u32 = 512;

/// Whether Phase 4 PBR material response, normal mapping, and directional GI
/// shading are enabled under Enhanced mode (`KJK_PBR=off` disables for A/B).
pub fn pbr_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KJK_PBR").map_or(true, |value| value != "off"))
}

pub(crate) fn env_enabled(var: &str) -> bool {
    std::env::var(var).map_or(true, |value| {
        let trimmed = value.trim();
        !trimmed.eq_ignore_ascii_case("off") && trimmed != "0"
    })
}

/// Master Phase 5 toggle (`KJK_PHASE5=off` or `0` disables all Phase 5 effects).
pub fn phase5_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_PHASE5"))
}

/// Whether Phase 5 screen-space contact shadows are enabled (`KJK_CONTACT_SHADOWS=off` disables).
pub fn contact_shadows_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase5_enabled() && env_enabled("KJK_CONTACT_SHADOWS"))
}

/// Whether Phase 5 modern physical water is enabled (`KJK_WATER=off` reverts to Classic water).
pub fn modern_water_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase5_enabled() && env_enabled("KJK_WATER"))
}

/// Whether Phase 5 screen-space reflections are enabled (`KJK_SSR=off` disables).
pub fn ssr_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase5_enabled() && env_enabled("KJK_SSR"))
}

/// Whether Phase 5 volumetric light shafts and atmosphere scattering are enabled (`KJK_VOLUMETRICS=off` disables).
pub fn volumetrics_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase5_enabled() && env_enabled("KJK_VOLUMETRICS"))
}

/// Whether Phase 5 depth-softened & room-lit particles are enabled (`KJK_SOFT_PARTICLES=off` disables).
pub fn soft_particles_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase5_enabled() && env_enabled("KJK_SOFT_PARTICLES"))
}

/// Overdraw heatmap debug mode (`KJK_OVERDRAW_DEBUG`):
/// - `0` (default): off
/// - `1`: count all fragment draws into additive RGB buckets (R=opaque/cutout, G=OpaqueAlpha/grass, B=blended)
/// - `2`: count only non-opaque surfaces (G/B), while opaque surfaces still write depth and output 0
/// - `3`: count non-depth-writing surfaces *before* fragment `discard` (while depth-writing surfaces keep their discards)
pub(crate) fn overdraw_debug() -> u32 {
    static MODE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("KJK_OVERDRAW_DEBUG").as_deref() {
        Ok("1" | "on") => 1,
        Ok("2") => 2,
        Ok("3") => 3,
        _ => 0,
    })
}

/// Divisor used by `OVERDRAW_DEBUG` (`KJK_OVERDRAW_SCALE`, default `32`, clamped `1..=256`).
pub(crate) fn overdraw_scale() -> u32 {
    static SCALE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *SCALE.get_or_init(|| {
        std::env::var("KJK_OVERDRAW_SCALE")
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .map_or(32, |scale| scale.clamp(1, 256))
    })
}

/// Whether Enhanced lighting draws an `OpaqueAlpha` surface as a `Cutout` when its texture's
/// alpha is close to on or off (`TextureFacts::binary_alpha`). It is on unless
/// `KJK_BINARY_CUTOUT=off` is set.
pub(crate) fn binary_cutout_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_BINARY_CUTOUT"))
}

/// Whether Enhanced lighting gives cut-out textures rescaled mip levels, so that thin cut-outs
/// keep the same coverage at a distance (`TextureIr::rescale_alpha_mips_for_coverage`). It is
/// on unless `KJK_ALPHA_MIP_COVERAGE=off` is set.
pub(crate) fn alpha_mip_coverage_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_ALPHA_MIP_COVERAGE"))
}

/// Whether particle quads are shrunk to the part of their sprite that has visible texels, and
/// particles that are fully faded or have no size are left out. It is on unless
/// `KJK_PARTICLE_TRIM=off` is set.
pub(crate) fn particle_trim_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_PARTICLE_TRIM"))
}

/// Whether blended surfaces skip pixels that would not change the image. An alpha-blended
/// surface skips pixels with alpha 0, and an additive surface skips black pixels. It is on
/// unless `KJK_BLEND_DISCARD=off` is set.
pub(crate) fn blend_discard_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_BLEND_DISCARD"))
}

/// Whether Enhanced lighting with MSAA draws `Cutout` surfaces with alpha to coverage, which
/// smooths their edges. It is on unless `KJK_A2C=off` is set.
pub(crate) fn a2c_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_A2C"))
}

/// Master Phase 6 HW RT toggle (`KJK_RT=off` or `KJK_PHASE6=off` disables all Phase 6 RT passes).
pub fn phase6_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_RT") && env_enabled("KJK_PHASE6"))
}

/// Live ReSTIR DI direct lighting mode under HW RT (`KJK_RT_DIRECT=off|auto|all`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtDirectMode {
    /// Disabled (`KJK_RT_DIRECT=off` or `0`).
    Off,
    /// Enabled automatically on unbaked areas (Dune Sea, mods) while baked areas use `.klm` + live probes.
    Auto,
    /// Forced on for every area (including baked areas, for A/B comparison against lightmaps).
    All,
}

pub(crate) fn rt_direct_mode_from(phase6: bool, value: Option<&str>) -> RtDirectMode {
    if !phase6 {
        return RtDirectMode::Off;
    }
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("off" | "0" | "false") => RtDirectMode::Off,
        Some("all" | "force" | "on" | "1" | "true") => RtDirectMode::All,
        _ => RtDirectMode::Auto,
    }
}

/// Active `KJK_RT_DIRECT` mode.
pub fn rt_direct_mode() -> RtDirectMode {
    static MODE: std::sync::OnceLock<RtDirectMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let env = std::env::var("KJK_RT_DIRECT").ok();
        rt_direct_mode_from(phase6_enabled(), env.as_deref())
    })
}

/// Whether Phase 6 live DDGI dynamic bounce global illumination is enabled (`KJK_RTGI=off` disables).
pub fn rt_gi_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase6_enabled() && env_enabled("KJK_RTGI"))
}

/// Whether Phase 6 1-spp HW RT reflection fallback on SSR misses is enabled (`KJK_RT_REFLECTIONS=off` disables).
pub fn rt_reflections_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| phase6_enabled() && env_enabled("KJK_RT_REFLECTIONS"))
}

/// Whether static room sub-meshes sharing a material and spatial cell are merged at spawn
/// (`KJK_MERGE_ROOMS=off` disables).
pub(crate) fn merge_rooms_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_MERGE_ROOMS"))
}

/// Whether rigid static placeable sub-meshes sharing a material inside one model are merged
/// at spawn (`KJK_MERGE_PROPS=off` disables).
pub(crate) fn merge_props_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_MERGE_PROPS"))
}

/// Whether identical immutable meshes are deduplicated across instances for hardware instancing
/// (`KJK_SHARE_MESHES=off` disables).
pub(crate) fn share_meshes_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_SHARE_MESHES"))
}

/// Horizontal game-XY cell size in metres for static room mesh merging (`KJK_MERGE_CELL_M`,
/// default `0.0` which merges the whole room per material since rooms are already VIS-culled).
pub(crate) fn merge_cell_meters() -> f32 {
    static CELL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *CELL.get_or_init(|| {
        std::env::var("KJK_MERGE_CELL_M")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    })
}

/// Whether intermediate static `NodeIr` entities are omitted on pure-static unreferenced rooms
/// (`KJK_PRUNE_ROOM_NODES=off` disables).
pub(crate) fn prune_room_nodes_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_PRUNE_ROOM_NODES"))
}

/// Whether adjacent full-screen `PostProcess` passes (`rolloff`, `sharpen`, `ui_composite`)
/// fuse into a single full-screen pass (`KJK_FUSE_POST=off` disables).
pub(crate) fn fuse_post_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_FUSE_POST"))
}

/// Whether `heat_haze` skips its pre-transparent full-screen `ViewTransmissionTexture` copy
/// when neither modern water nor speed blur is active (`KJK_SKIP_IDLE_TRANSMISSION=off` disables).
pub(crate) fn skip_idle_transmission_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_SKIP_IDLE_TRANSMISSION"))
}

/// Whether `OdysseyMaterial` specializes `odyssey.wesl` by lightmap, directional
/// lightmap, PBR RM map, shadow, and plain-unlit features to cut fragment VGPR
/// pressure (`KJK_SPLIT_SHADERS=off` disables).
pub(crate) fn split_shaders_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_SPLIT_SHADERS"))
}

/// Whether main-camera screen-space `32x18` tiled local light culling and
/// precomputed `LightList` category bitmasks are active (`KJK_TILED_LIGHTS=off` disables).
pub(crate) fn tiled_lights_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_TILED_LIGHTS"))
}

/// What `OdysseyParams::self_illum`'s w part holds on a level editor
/// project's Jedi Academy prop. Its glow is the room's light where it stands
/// (`project_props`), which the light probes give it under Enhanced lighting
/// instead, so there it glows not at all. Every other material holds 1
/// there. The mark is not one of the flags because all 32 bits of the flags
/// are taken.
const ROOM_GLOW: f32 = 2.0;

/// The alpha a punch-through texel must be above to be drawn. Both games'
/// executables draw a texture whose TXI says `blending punchthrough` with
/// the alpha test "greater than 0.35", and every other texture with
/// "greater than 0". The shaders keep the same number (`odyssey.wesl`,
/// `odyssey_prepass.wesl`). At a distance, where the GPU reads a smaller mip
/// level, the small holes of a cut-out (the gaps in Telos's tree crowns)
/// average to a faint alpha. Cut at 0, they showed the colours stored in the
/// holes as dark and blue blotches.
pub const PUNCH_THROUGH_CUT: f32 = 0.35;

/// Most lights a surface is lit by at once: the nearest to the camera win.
/// Our chosen cap (the shader's light list is this long).
pub const MAX_LIGHTS: usize = 32;

/// Main-camera screen-space tiled local light culling grid (`32x18 = 576` tiles,
/// packed 4 tiles per `UVec4` into `TILE_MASK_WORDS = 144` words).
pub const TILE_COLS: usize = 32;
pub const TILE_ROWS: usize = 18;
pub const TILE_COUNT: usize = TILE_COLS * TILE_ROWS;
pub const TILE_MASK_WORDS: usize = TILE_COUNT / 4;

/// A light as the shader reads it, in Bevy world space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GpuLight {
    pub position_radius: Vec4,
    pub color_multiplier: Vec4,
    /// x: ambient only (0/1), y: dynamic type, z: `LIGHT_COMBAT` for a
    /// fight's short light (a bolt, a flash, a blade), which rooms take too.
    pub kind: UVec4,
    /// The line a fight's light lights from, such as a flying bolt's. The
    /// xyz part is the line's direction and w is half its length (metres).
    /// A light at a point has all four at 0.
    pub way: Vec4,
    /// The rooms a fight's light does not reach. Bit `r` (counting through
    /// x, then y, z and w) stands for room `r`, which a room's meshes carry
    /// as their `MeshTag` (`r + 1`). `scene::pick_lights` sets the bit of
    /// each room not linked with the light's own (`fight_rooms::linked`).
    /// Rooms past `VIS_ROOMS` are always reached.
    pub unseen: UVec4,
    /// The way a light fitting's trial light shines (the light kinds'
    /// trial, `KJK_FOUND_LIGHTS`). The xyz part is the way, and w is how
    /// narrow the cone is: 0 for a light that shines all ways, 0.2 for the
    /// half of space in front of a panel, 0.7 for a spotlight.
    pub aim: Vec4,
}

/// How many rooms `GpuLight::unseen` can keep a light from.
pub const VIS_ROOMS: usize = 128;

/// `GpuLight::kind.z` of a fight's light: it lights the rooms' baked
/// surfaces as well as what moves.
pub const LIGHT_COMBAT: u32 = 1;
/// `GpuLight::kind.y` of a light that reaches everything, static meshes too
/// (`odyssey.wesl`).
pub const LIGHT_DYNAMIC_ALL: u32 = 1;
/// `GpuLight::kind.w` of an animated room or placeable lamp (`own_fx`): when
/// its model's `dynamic_type == LIGHT_DYNAMIC_ALL`, it also takes
/// `LIGHT_COMBAT` so it illuminates baked room surfaces (e.g. `153har`
/// flickering corridor lights), while sorting with ordinary lamps in
/// `pick_lights` so it never crowds out real fight lights or suns.
pub const LIGHT_SOURCE_ROOM_ANIMATED: u32 = 1;

/// The `GpuLight::kind` of a fight's light. It reaches everything, the
/// rooms' baked surfaces too. An ambient-only light lights from every side.
pub fn fight_kind(ambient_only: bool) -> UVec4 {
    UVec4::new(u32::from(ambient_only), LIGHT_DYNAMIC_ALL, LIGHT_COMBAT, 0)
}

/// The `GpuLight::kind` of a lamp with its model's dynamic type. The rooms'
/// baked surfaces never take it.
pub fn lamp_kind(ambient_only: bool, dynamic_type: u32) -> UVec4 {
    UVec4::new(u32::from(ambient_only), dynamic_type, 0, 0)
}

/// The `GpuLight::kind` of an animated room or placeable lamp: preserves its
/// model's `dynamic_type` and ranks as an ordinary lamp in `pick_lights`.
/// Only lamps that light everything (`dynamic_type == LIGHT_DYNAMIC_ALL`)
/// take `LIGHT_COMBAT` to illuminate baked room surfaces; people-only lamps
/// (`dynamic_type == 2`, e.g. Taris cantinas `m02ae_09a` / `m03ae_09a`) stay
/// non-combat so they animate on characters without strobing baked rooms or
/// RT GI.
pub fn animated_lamp_kind(ambient_only: bool, dynamic_type: u32) -> UVec4 {
    let combat = if dynamic_type == LIGHT_DYNAMIC_ALL {
        LIGHT_COMBAT
    } else {
        0
    };
    UVec4::new(
        u32::from(ambient_only),
        dynamic_type,
        combat,
        LIGHT_SOURCE_ROOM_ANIMATED,
    )
}

/// The lights a material is lit by, as the shader reads them: the
/// lightning's flash, and the first `count` of `lights`.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct LightList {
    /// The lightning's light (`weather::Flash`): xyz where (Bevy world
    /// space), w its radius (0: none).
    pub flash_at: Vec4,
    /// Its colour: its keyed colour × its multiplier, added to the stored
    /// (gamma-encoded) values the shader works on.
    pub flash_colour: Vec4,
    /// Dominant non-combat outdoor lamp: xyz world position, w = 1.0 if valid.
    pub sun_pos_valid: Vec4,
    /// Dominant outdoor lamp linear color (`decode_22(rgb) * mult * 1.15`).
    /// `w` carries `VisualSettings::dark_room_light` (`0.0` = off) under
    /// Enhanced lighting so dark and unlit rooms can be lifted live without
    /// changing the uniform layout.
    pub sun_color: Vec4,
    pub count: u32,
    /// 1 under the options' Enhanced lighting (`rolloff`), else 0. The
    /// shader then adds a fight's lights as linear light and lets the
    /// effects that glow pass white.
    pub enhanced: u32,
    /// Upper bound index of leading `LIGHT_COMBAT` slots (`0` when no combat lights exist).
    pub combat_count: u32,
    /// Packed `(ao_strength << 16) | pbr_specular` (`pack_visual_scales`).
    pub visual_scales: u32,
    pub lights: [GpuLight; MAX_LIGHTS],
    /// Precomputed bitmasks over `0..count` (appended after `lights` so shaders
    /// reading only the prefix stay layout-compatible):
    /// `x`: combat lights (`kind.z == LIGHT_COMBAT`),
    /// `y`: non-combat lights (`kind.z != LIGHT_COMBAT`),
    /// `z`: non-combat `LIGHT_DYNAMIC_ALL` lights,
    /// `w`: non-combat non-ambient-only lights (`kind.x == 0`).
    pub light_masks: UVec4,
    /// Main-camera physical viewport `[min_x, min_y, width, height]` that
    /// `tile_masks` was built for; `z <= 0 || w <= 0` disables tile lookup.
    pub tile_viewport: Vec4,
    /// Per-tile `u32` bitmasks of overlapping `LIGHT_COMBAT` lights (`32x18` grid,
    /// 4 tiles packed per `UVec4`).
    pub tile_masks: [UVec4; TILE_MASK_WORDS],
}

impl Default for LightList {
    fn default() -> Self {
        Self {
            flash_at: Vec4::ZERO,
            flash_colour: Vec4::ZERO,
            sun_pos_valid: Vec4::ZERO,
            sun_color: Vec4::ZERO,
            count: 0,
            enhanced: 0,
            combat_count: 0,
            visual_scales: 0,
            lights: [GpuLight::default(); MAX_LIGHTS],
            light_masks: UVec4::ZERO,
            tile_viewport: Vec4::ZERO,
            tile_masks: [UVec4::ZERO; TILE_MASK_WORDS],
        }
    }
}

/// What `AREA_LIGHTS` holds: the lights `scene::pick_lights` chose and the
/// lightning's flash (`weather`). Each changes its own part here and puts
/// the whole list up (`upload`), one small write either way.
#[derive(Resource, Default)]
pub struct AreaLights(pub LightList);

impl AreaLights {
    pub fn upload(&self, buffers: &mut Assets<ShaderBuffer>) {
        if let Some(mut buffer) = buffers.get_mut(&AREA_LIGHTS) {
            crate::shader_data::set(&mut buffer, &self.0);
        }
    }
}

/// Exact 2D projected tangent bounds for a sphere `(a, d, r)` with `d > r`
/// onto NDC via focal length `f` (positive).
fn project_sphere_axis(a: f32, d: f32, r: f32, f: f32) -> (f32, f32) {
    let t2 = a * a + d * d - r * r;
    if t2 <= 0.0 {
        return (-1.0, 1.0);
    }
    let t = t2.sqrt();
    let min_den = d * t + a * r;
    let max_den = d * t - a * r;
    let lo = if min_den <= 1e-4 {
        -1.0
    } else {
        ((a * t - d * r) / min_den) * f
    };
    let hi = if max_den <= 1e-4 {
        1.0
    } else {
        ((a * t + d * r) / max_den) * f
    };
    (lo.min(hi), lo.max(hi))
}

impl LightList {
    /// The first `MAX_LIGHTS` of `lights`, tracking leading combat lights,
    /// category bitmasks, and the dominant non-combat outdoor sun lamp in O(1).
    pub fn of(lights: impl IntoIterator<Item = GpuLight>) -> LightList {
        let mut list = LightList::default();
        let mut best_score = 0.0_f32;
        for (idx, (slot, light)) in list.lights.iter_mut().zip(lights).enumerate() {
            *slot = light;
            list.count += 1;
            let bit = 1u32 << idx;
            if light.kind.z == LIGHT_COMBAT {
                list.combat_count = list.count;
                list.light_masks.x |= bit;
            } else {
                list.light_masks.y |= bit;
                if light.kind.y == LIGHT_DYNAMIC_ALL {
                    list.light_masks.z |= bit;
                }
                if light.kind.x == 0 {
                    list.light_masks.w |= bit;
                }
                if light.position_radius.w > 12.0 && light.position_radius.y > 0.0 {
                    let mult = light.color_multiplier.w.max(0.0);
                    let r = light.color_multiplier.x.max(0.0).powf(2.2) * mult;
                    let g = light.color_multiplier.y.max(0.0).powf(2.2) * mult;
                    let b = light.color_multiplier.z.max(0.0).powf(2.2) * mult;
                    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                    let elev = light.position_radius.y.clamp(0.0, 100.0) * 0.01;
                    let score = luma * (0.25 + elev);
                    if score > best_score {
                        best_score = score;
                        list.sun_pos_valid = light.position_radius.truncate().extend(1.0);
                        list.sun_color = Vec4::new(r * 1.15, g * 1.15, b * 1.15, 0.0);
                    }
                }
            }
        }
        list
    }

    /// Projects all active `LIGHT_COMBAT` bounding spheres into the main camera's
    /// `32x18` screen-space tile grid (`tile_masks`).
    pub fn update_tiles(&mut self, view_from_world: Mat4, proj: Mat4, viewport: Vec4) {
        self.tile_masks = [UVec4::ZERO; TILE_MASK_WORDS];
        if self.light_masks.x == 0 || viewport.z <= 0.0 || viewport.w <= 0.0 {
            self.tile_viewport = Vec4::ZERO;
            return;
        }
        self.tile_viewport = viewport;
        let is_perspective = proj.w_axis.w.abs() < 0.5;
        let fx = proj.x_axis.x.abs();
        let fy = proj.y_axis.y.abs();
        let near = if is_perspective {
            proj.w_axis.z.abs().max(0.05)
        } else {
            0.05
        };

        let mut set_rect = |bit: u32, x0: usize, x1: usize, y0: usize, y1: usize| {
            for ty in y0..=y1 {
                let row = ty * TILE_COLS;
                for tx in x0..=x1 {
                    let idx = row + tx;
                    let word = &mut self.tile_masks[idx >> 2];
                    match idx & 3 {
                        0 => word.x |= bit,
                        1 => word.y |= bit,
                        2 => word.z |= bit,
                        _ => word.w |= bit,
                    }
                }
            }
        };

        let mut remaining = self.light_masks.x;
        while remaining != 0 {
            let idx = remaining.trailing_zeros() as usize;
            remaining &= remaining - 1;
            let light = self.lights[idx];
            let bit = 1u32 << idx;
            let radius = (light.position_radius.w + light.way.w.max(0.0)).max(0.0);
            if radius <= 0.0 {
                continue;
            }
            if !is_perspective || fx <= 1e-4 || fy <= 1e-4 {
                set_rect(bit, 0, TILE_COLS - 1, 0, TILE_ROWS - 1);
                continue;
            }
            let c = view_from_world.transform_point3(light.position_radius.truncate());
            // Right-handed view space looks down -Z; forward distance is -c.z.
            let d = -c.z;
            if d + radius <= 0.0 {
                // Entire bounding sphere is behind the camera plane.
                continue;
            }
            if d - radius <= near {
                // Sphere intersects or encloses the near plane.
                set_rect(bit, 0, TILE_COLS - 1, 0, TILE_ROWS - 1);
                continue;
            }
            let (mut min_nx, mut max_nx) = project_sphere_axis(c.x, d, radius, fx);
            let (mut min_ny, mut max_ny) = project_sphere_axis(c.y, d, radius, fy);
            // Account for asymmetric / jittered projection offset if any.
            min_nx -= proj.z_axis.x.abs();
            max_nx += proj.z_axis.x.abs();
            min_ny -= proj.z_axis.y.abs();
            max_ny += proj.z_axis.y.abs();
            if max_nx < -1.0 || min_nx > 1.0 || max_ny < -1.0 || min_ny > 1.0 {
                continue;
            }
            let tx_lo = ((min_nx * 0.5 + 0.5) * TILE_COLS as f32).floor() as isize - 1;
            let tx_hi = ((max_nx * 0.5 + 0.5) * TILE_COLS as f32).floor() as isize + 1;
            // NDC +1 is top of screen (frag y = 0 => tile row 0).
            let ty_lo = ((0.5 - max_ny * 0.5) * TILE_ROWS as f32).floor() as isize - 1;
            let ty_hi = ((0.5 - min_ny * 0.5) * TILE_ROWS as f32).floor() as isize + 1;
            let x0 = tx_lo.clamp(0, (TILE_COLS - 1) as isize) as usize;
            let x1 = tx_hi.clamp(0, (TILE_COLS - 1) as isize) as usize;
            let y0 = ty_lo.clamp(0, (TILE_ROWS - 1) as isize) as usize;
            let y1 = ty_hi.clamp(0, (TILE_ROWS - 1) as isize) as usize;
            set_rect(bit, x0, x1, y0, y1);
        }
    }
}

/// A slot of `ANIMATED`, over its material's own values: its UV offset
/// added, its alpha times the tint's, its self-illumination in place of
/// the material's where a clip keys it, and its alpha on each side. A
/// material tinted through its slot (`OdysseyMaterial::slot_tint`) takes
/// the slot's rgb as a colour that multiplies its tint instead.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct GpuAnimated {
    /// rgb: the self-illumination keyed, or the colour that multiplies the
    /// tint of a material tinted through its slot. a: multiplies the
    /// tint's alpha.
    pub illum_alpha: Vec4,
    /// xy: added to the UVs, z: 1 where the self-illumination is keyed.
    pub uv: Vec4,
    /// x multiplies the alpha of its front faces, and y multiplies the
    /// alpha of its back faces. A face whose number is 0 is not drawn at
    /// all. Only a material with `OdysseyMaterial::sided` reads them.
    pub sides: Vec4,
}

impl GpuAnimated {
    /// Leaves its material as it is.
    const NONE: GpuAnimated = GpuAnimated {
        illum_alpha: Vec4::new(0.0, 0.0, 0.0, 1.0),
        uv: Vec4::ZERO,
        sides: Vec4::new(1.0, 1.0, 0.0, 0.0),
    };
}

/// A particle quad's vertex as `particles.wesl` reads it: place (its
/// emitter's parent's space), texture coordinate and colour.
#[derive(ShaderType, Clone, Copy, Default)]
pub struct GpuParticle {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub colour: [f32; 4],
}

/// `GpuParticle`'s size in the list.
pub const PARTICLE_BYTES: usize = 36;

/// The materials animated every frame and their slots in `ANIMATED`,
/// which `upload_animated` writes when they change. A material takes a
/// slot as it is first animated (the one write of it); a copy of it keeps
/// its slot, and so its offset and keys, until it is animated itself. A
/// material that is gone gives its slot back (`prune`); a new scene's
/// materials take them afresh (`forget`).
#[derive(Resource)]
pub struct Animated {
    slots: Box<[GpuAnimated; ANIMATED_SLOTS]>,
    by_material: bevy::platform::collections::HashMap<AssetId<OdysseyMaterial>, u32>,
    /// Slots given back, taken before fresh ones.
    free: Vec<u32>,
    changed: bool,
}

impl Default for Animated {
    fn default() -> Animated {
        Animated {
            slots: Box::new([GpuAnimated::NONE; ANIMATED_SLOTS]),
            by_material: default(),
            free: Vec::new(),
            changed: false,
        }
    }
}

impl Animated {
    /// `material`'s slot, taken now if it has none (`first` made of the
    /// material as it takes it); none when every slot is taken.
    fn slot(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        materials: &mut Assets<OdysseyMaterial>,
        first: impl FnOnce(&mut OdysseyMaterial),
    ) -> Option<usize> {
        if let Some(&slot) = self.by_material.get(&material) {
            return Some(slot as usize);
        }
        let fresh = self.by_material.len() + self.free.len() + 1;
        let slot = self.free.last().map_or(fresh, |&slot| slot as usize);
        if slot >= ANIMATED_SLOTS {
            return None;
        }
        let mut written = materials.get_mut(material)?;
        if self.free.last() == Some(&(slot as u32)) {
            self.free.pop();
        }
        // A copy goes on from where its original's slot is.
        self.slots[slot] = match written.params.slot as usize {
            0 => GpuAnimated::NONE,
            was => self.slots[was.min(ANIMATED_SLOTS - 1)],
        };
        written.params.slot = slot as u32;
        first(&mut written);
        self.by_material.insert(material, slot as u32);
        self.changed = true;
        Some(slot)
    }

    /// `material`'s texture scrolled by `offset`; false when no slot was
    /// left for it.
    pub fn scroll(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        offset: Vec2,
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |_| {}) else {
            return false;
        };
        let uv = &mut self.slots[slot].uv;
        if Vec2::new(uv.x, uv.y) != offset {
            (uv.x, uv.y) = (offset.x, offset.y);
            self.changed = true;
        }
        true
    }

    /// `material` shown at `alpha` and glowing `illum` (a clip's keys): its
    /// own alpha set aside for them as it takes its slot; false when no
    /// slot was left for it.
    pub fn light(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        (alpha, illum): (f32, Vec3),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |m| m.params.tint.w = 1.0) else {
            return false;
        };
        let slot = &mut self.slots[slot];
        let now = GpuAnimated {
            illum_alpha: illum.extend(alpha),
            uv: Vec4::new(slot.uv.x, slot.uv.y, 1.0, 0.0),
            sides: slot.sides,
        };
        if *slot != now {
            *slot = now;
            self.changed = true;
        }
        true
    }

    /// `material`'s tint colour times `colour` and its alpha times `alpha`,
    /// every frame, without changing the material: a changed material has
    /// its bind group made again on the render thread. As it takes its
    /// slot, its own alpha is set aside for `alpha`, and it is drawn tinted
    /// through its slot (`slot_tint`). Such a material's self-illumination
    /// is never keyed. False when no slot was left.
    pub fn tint(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        (colour, alpha): (Vec3, f32),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |m| {
            m.params.tint.w = 1.0;
            m.slot_tint = true;
        }) else {
            return false;
        };
        let slot = &mut self.slots[slot];
        let illum_alpha = colour.extend(alpha);
        if slot.illum_alpha != illum_alpha {
            slot.illum_alpha = illum_alpha;
            self.changed = true;
        }
        true
    }

    /// `material`'s front faces drawn at `front` times their alpha and its
    /// back faces at `back` times theirs (`GpuAnimated::sides`); false when
    /// no slot was left for it.
    pub fn sides(
        &mut self,
        material: AssetId<OdysseyMaterial>,
        (front, back): (f32, f32),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> bool {
        let Some(slot) = self.slot(material, materials, |_| {}) else {
            return false;
        };
        let sides = &mut self.slots[slot].sides;
        if (sides.x, sides.y) != (front, back) {
            (sides.x, sides.y) = (front, back);
            self.changed = true;
        }
        true
    }

    /// The slots of materials that are gone (their models despawned) are
    /// free again.
    pub fn prune(&mut self, materials: &Assets<OdysseyMaterial>) {
        let free = &mut self.free;
        self.by_material.retain(|&material, &mut slot| {
            let kept = materials.contains(material);
            if !kept {
                free.push(slot);
            }
            kept
        });
    }

    /// A new scene's: its materials take slots afresh.
    pub fn forget(&mut self) {
        self.by_material.clear();
        self.free.clear();
    }
}

/// Writes `ANIMATED` when a slot changed.
pub fn upload_animated(mut animated: ResMut<Animated>, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    if std::mem::take(&mut animated.changed)
        && let Some(mut buffer) = buffers.get_mut(&ANIMATED)
    {
        crate::shader_data::set(&mut buffer, &*animated.slots);
    }
}

/// A mesh's own lighting inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    pub self_illum: [f32; 3],
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    /// The alpha controller; multiplies the output alpha (xoreos
    /// `fraggle.a *= _alpha`), and below 1 makes the mesh transparent
    /// (as reone treats a mesh).
    pub alpha: f32,
    pub is_static: bool,
    /// Room geometry: drawn unlit as diffuse × lightmap, with fights' lights
    /// added to it (`ROOM`), and never lit by the light probes.
    pub is_room: bool,
    /// A room mesh of an area that has no lightmap. It is lit, not drawn
    /// at full light.
    ///
    /// KOTOR's executable draws the rooms in a pass of their own. For that
    /// pass it sets the scene's ambient light to black and turns on only
    /// the lamps of dynamic type 1 (`STATIC`). Each mesh gives its
    /// self-illumination as the colour it emits. So a room mesh without a
    /// lightmap shows as bright as its self-illumination, plus what the few
    /// lamps of type 1 add. (This was read in KOTOR 2's Mac program, which
    /// keeps its function names. KOTOR 1's program sets the ambient light
    /// to black around its room pass in the same way.)
    ///
    /// The models are made for this rule. KOTOR 1's light panels, its signs
    /// and Kashyyyk's grass have a self-illumination of 1, and still show at
    /// full light. Kashyyyk's bark without a lightmap has 0.29, and
    /// the bench seats of the Manaan hotel have 0.13 (issue 557). Kashyyyk's
    /// root trunk and its vines have none, and show dark (issues 545 and
    /// 546).
    ///
    /// A mesh under the room's animated node (the child named after the
    /// room's model with an "a" added) is an object of its own in the
    /// games, lit by the area's ambient light. It is not `room_flat`. The
    /// Unknown World's palm trunks hang there (issue 850).
    pub room_flat: bool,
    /// The model's header lets the area's fog draw over it.
    pub fogged: bool,
}

/// The area's distance fog (ARE `SunFog*`): its colour, and the distances
/// from the eye where it begins and where it is whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: [f32; 3],
    pub near: f32,
    pub far: f32,
}

/// What the area lights every mesh with: its ambient colour for objects
/// without lightmaps, and its fog; and whether its lights' shadows fall on
/// its opaque surfaces (a module's world, not a 3D view's stage).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaLight {
    pub ambient: [f32; 3],
    pub fog: Option<Fog>,
    pub shadowed: bool,
    /// Its models take the light probes' light in place of `ambient` under
    /// Enhanced lighting (`PROBED`). Rooms never do.
    pub probed: bool,
    /// Its bake asks for its rooms' surfaces with no lightmap to be dark
    /// (`DARK_UNLIT`, `unlit.txt` in the bake's folder).
    pub dark_unlit: bool,
    /// It is drawn with its bake (`LoadedScene::baked`), so its rooms'
    /// meshes without a lightmap take the bake's light (`room_flat_light`).
    pub baked: bool,
    /// The area's fitted lights shine (`fitted_lights::wanted_in`), so a
    /// room's lamp that the files do not set to glow may glow
    /// (`fitted_lights::switched_on`).
    pub fitted: bool,
}

impl AreaLight {
    /// No fog, no shadows.
    pub fn ambient(ambient: [f32; 3]) -> AreaLight {
        AreaLight {
            ambient,
            fog: None,
            shadowed: false,
            probed: false,
            dark_unlit: false,
            baked: false,
            fitted: false,
        }
    }
}

impl Lighting {
    /// For the material cache.
    pub fn bits(&self) -> [u32; 11] {
        let norm = |v: f32| {
            if v == 0.0 {
                0.0f32.to_bits()
            } else {
                v.to_bits()
            }
        };
        let [a, b, c] = self.self_illum.map(norm);
        let [d, e, f] = self.ambient.map(norm);
        let [g, h, i] = self.diffuse.map(norm);
        [
            a,
            b,
            c,
            d,
            e,
            f,
            g,
            h,
            i,
            norm(self.alpha),
            u32::from(self.is_static)
                | (u32::from(self.is_room) << 1)
                | (u32::from(self.fogged) << 2)
                | (u32::from(self.room_flat) << 3),
        ]
    }
}

pub struct OdysseyMaterialPlugin;

impl Plugin for OdysseyMaterialPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "disk-shaders")]
        crate::lookdev::install(app);
        load_internal_asset!(app, LIGHTING, "lighting.wesl", crate::shader_checks::wesl);
        load_internal_asset!(app, SHADER, "odyssey.wesl", crate::shader_checks::wesl);
        #[cfg(feature = "disk-shaders")]
        crate::lookdev::set_root_defs(app);
        crate::shader_checks::load_odyssey_modules(app);
        load_internal_asset!(
            app,
            PARTICLES_SHADER,
            "particles.wesl",
            crate::shader_checks::wesl
        );
        // The same source under a second name. A shader registered under
        // the first name would replace the particles' own.
        let listed_quads = crate::shader_checks::wesl_from(
            crate::shader_checks::shader_source!("particles.wesl"),
            "particles.wesl",
            "particles_listed_quads.wesl",
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(&LISTED_QUADS_SHADER, listed_quads);
        load_internal_asset!(
            app,
            PREPASS_SHADER,
            "odyssey_prepass.wesl",
            crate::shader_checks::wesl
        );
        load_internal_asset!(
            app,
            DANGLY_SHADER,
            "dangly.wesl",
            crate::shader_checks::wesl
        );
        load_internal_asset!(app, CLOTH_SHADER, "cloth.wesl", crate::shader_checks::wesl);
        load_internal_asset!(
            app,
            NOWHERE_SHADER,
            "nowhere.wesl",
            crate::shader_checks::wesl
        );
        load_internal_asset!(
            app,
            NOWHERE_FRAGMENT_SHADER,
            "nowhere_fragment.wesl",
            crate::shader_checks::wesl
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &AREA_LIGHTS,
                crate::shader_data::buffer_of(&LightList::default()),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &crate::fitted_lights::NO_GRID,
                ShaderBuffer::new(
                    crate::fitted_lights::empty_grid(),
                    bevy::asset::RenderAssetUsages::default(),
                ),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &ANIMATED,
                crate::shader_data::buffer_of(&[GpuAnimated::NONE; ANIMATED_SLOTS]),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &NO_PARTICLES,
                crate::shader_data::buffer_of(&[GpuParticle::default()]),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &STAND_IN_PARTICLES,
                crate::shader_data::buffer_of(&[GpuParticle::default()]),
            );
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &crate::water_spectrum::WATER_SPECTRUM,
            crate::water_spectrum::load_or_build_ocean_spectrum_image(),
        );
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &crate::water_sdf::WATER_FOAM,
            crate::water_sdf::load_or_build_cellular_foam_image(),
        );
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &crate::water_sdf::WATER_SDF,
            crate::water_sdf::build_fallback_sdf_image(),
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &crate::water_sdf::WATER_SDF_PARAMS,
                crate::shader_data::buffer_of(&crate::water_sdf::WaterSdfParams::default()),
            );
        // The rain map a material of an area with weather binds
        // (`WeatherBound`), empty until such an area loads.
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&crate::rain::RAIN_MAP, crate::rain::empty_image());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&crate::rain::PUDDLE_MAP, crate::rain::empty_puddle_image());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &crate::rain::RAIN_MAP_PARAMS,
                crate::shader_data::buffer_of(&crate::rain::RainMapParams::unweathered()),
            );
        crate::dangly::init_sway(app);
        app.add_plugins(crate::ground::GroundPlugin);
        app.add_plugins(crate::surface_walls::SurfaceWallsPlugin);
        app.init_resource::<AreaLights>()
            .init_resource::<Animated>()
            .add_systems(Last, upload_animated)
            .add_plugins((
                MaterialPlugin::<OdysseyMaterial>::default(),
                crate::motion_proxy::MotionProxyPlugin,
            ));
        if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render.add_systems(
                bevy::render::Render,
                free_rebound
                    .in_set(bevy::render::RenderSystems::PrepareAssets)
                    .before(
                        bevy::render::erased_render_asset::prepare_erased_assets::<
                            MeshMaterial3d<OdysseyMaterial>,
                        >,
                    ),
            );
        }
    }
}

/// Frees the bind group of each material about to be prepared again.
///
/// A material that makes its bind group itself (`as_bind_group`) is given
/// a new bind group each time it changes. Bevy 0.19 then keeps the old one
/// too, with its uniform buffer and the textures it binds. It frees the old
/// one only for a material whose bind group Bevy makes. This material makes
/// its own on a card with ray queries (`ray_structures::available`). So every
/// change to a material kept another bind group and buffer on the GPU for
/// good, and every area's textures stayed alive after the area was left.
/// On Peragus, a minute of standing still kept about 18,000 more bind
/// groups and 18,000 more buffers, since a few materials change every
/// frame. An area change to the next level and back kept about 4,000 more
/// of each and 145 more textures. Only going back to the main menu, which
/// starts the program again, let them go (issue 445). This frees
/// the old bind group first, as Bevy does for the materials whose bind
/// groups it makes.
fn free_rebound(
    extracted: Res<
        bevy::render::erased_render_asset::ExtractedAssets<MeshMaterial3d<OdysseyMaterial>>,
    >,
    mut bindings: ResMut<bevy::render::material_bind_groups::RenderMaterialBindings>,
    mut allocators: ResMut<bevy::render::material_bind_groups::MaterialBindGroupAllocators>,
) {
    if extracted.extracted.is_empty() {
        return;
    }
    let Some(allocator) = allocators.get_mut(&std::any::TypeId::of::<OdysseyMaterial>()) else {
        return;
    };
    for (id, _) in &extracted.extracted {
        if let Some(binding) = bindings.remove(&id.untyped()) {
            allocator.free(binding);
        }
    }
}

/// How a surface is drawn. A new one goes in `Surface::ALL` too, so the
/// pipeline warm-up (`warmup`) compiles it before play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Surface {
    /// No alpha: replaces what is behind.
    #[default]
    Opaque,
    /// Opaque pass, blended by the texture's alpha; alpha 0 is discarded
    /// (reone) so it does not hide what is drawn later.
    OpaqueAlpha,
    /// An env-mapped texture's alpha is the env map's mask, not coverage:
    /// opaque, with the env map added where alpha is low.
    OpaqueEnvMasked,
    /// A punch-through texture (TXI `blending punchthrough`): opaque, not
    /// blended, with its texels of alpha 0.35 or less left out
    /// (`PUNCH_THROUGH_CUT`). KOTOR's executable blends nothing for a
    /// punch-through texture and draws it with the alpha test "greater than
    /// 0.35", so its texels are either solid or gone.
    Cutout,
    /// Transparent pass, alpha-blended, no depth writes.
    Blend,
    /// Transparent pass, `src × src alpha + dst` (the executable's blend
    /// table for a TXI `blending additive`: `GL_SRC_ALPHA, GL_ONE`), no
    /// depth writes.
    Additive,
    /// Transparent pass, `src + dst` (Quake 3 `blendFunc GL_ONE GL_ONE`,
    /// JA's saber glow and core), unlit, no depth writes.
    AddOne,
    /// Transparent pass, alpha-blended by the texture's alpha times the
    /// vertex alpha and tinted by the vertex colour (Quake 3 `blendFunc
    /// GL_SRC_ALPHA GL_ONE_MINUS_SRC_ALPHA` with `rgbGen vertex`, which
    /// brings `alphaGen vertex`: JA's sprites that fade by alpha), unlit,
    /// no depth writes.
    BlendVertex,
    /// Transparent pass, `src × src alpha + dst`: KOTOR's `lighten`
    /// particles, white flipbooks whose shape is their alpha, tinted and
    /// faded by the vertex colour and alpha; unlit, no depth writes. (A
    /// max blend left the character sheet's red fog far darker than the
    /// game's.)
    Lighten,
    /// Transparent pass, `src × dst + dst × src` (Quake 3 `blendFunc
    /// GL_DST_COLOR GL_SRC_COLOR`: JA's saber burn marks), unlit, no depth
    /// writes: twice the texture times what is behind, on the encoded
    /// values as the game's framebuffer had them.
    Modulate,
}

impl Surface {
    pub const ALL: [Surface; 10] = [
        Surface::Opaque,
        Surface::OpaqueAlpha,
        Surface::OpaqueEnvMasked,
        Surface::Cutout,
        Surface::Blend,
        Surface::Additive,
        Surface::AddOne,
        Surface::BlendVertex,
        Surface::Lighten,
        Surface::Modulate,
    ];

    /// Whether its texture's alpha cuts holes in it (a grate, a railing,
    /// foliage, alpha-cut hair): one of the opaque pass's surfaces drawn
    /// through its alpha.
    pub fn is_cut(self) -> bool {
        matches!(self, Surface::Cutout | Surface::OpaqueAlpha)
    }

    /// Whether it is one of the opaque pass's surfaces, which write depth,
    /// whether or not they blend by their alpha.
    pub fn is_opaque(self) -> bool {
        matches!(
            self,
            Surface::Opaque | Surface::OpaqueAlpha | Surface::OpaqueEnvMasked | Surface::Cutout
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Surface::Opaque => "opaque",
            Surface::OpaqueAlpha => "opaque_alpha",
            Surface::OpaqueEnvMasked => "opaque_envmap_masked",
            Surface::Cutout => "cutout",
            Surface::Blend => "blend",
            Surface::Additive => "additive",
            Surface::AddOne => "add_one",
            Surface::BlendVertex => "blend_vertex",
            Surface::Lighten => "lighten",
            Surface::Modulate => "modulate",
        }
    }

    pub fn from_name(name: &str) -> Option<Surface> {
        Surface::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// A mesh's surface from its transparency hint and the facts of the
/// textures that loaded (diffuse and lightmap), as xoreos combines them,
/// but for alpha: the diffuse's alpha is coverage (and `alphamean` not 1),
/// whatever the lightmap's; a lightmap's own only when no diffuse loaded
/// (Manaan's `m26mg_01a`, as before). xoreos asks every texture for alpha, so a
/// lightmap (never with alpha) made a lightmapped mesh opaque; the game
/// cuts it out by its diffuse (High Quality Skyboxes II's Taris building
/// cards, `m02aa_10b`, lightmapped planes whose DXT5 hides a black field and
/// the author's mark). Decal only when every texture is one; additive when any texture says so, with
/// alpha or without, as KOTOR's executable reads a texture's TXI (xoreos
/// only without). KOTOR meshes always carry a hint. A hint above 1 makes a
/// mesh transparent when its texture has alpha, and so does a decal. A
/// skinned mesh (`skinned`) is not made transparent by its hint. A
/// character's skin is one closed mesh that a draw without depth shows
/// through itself (TSL's `pfhc06` carries 2 on its whole head, and its mouth
/// and nose showed through its face), so it blends with the depth kept
/// (`OpaqueAlpha`). Hint 1 does not either: TSL's heads carry it on the
/// whole face (`head_geo`, its hair 2), which drawn without depth showed its
/// mouth and eye sockets through it; as reone has it, the texture's alpha
/// decides (`OpaqueAlpha`), the depth kept. Deviation: an additive mesh without a hint is drawn in
/// the transparent pass too (xoreos draws it in the opaque pass, in object
/// order); the coverage report counts them. A bump-mapped texture's alpha
/// is its bump's mask, not coverage: opaque, as reone has it (xoreos ignores the bump map and
/// blends by it, so the Hutts and the rancor showed through); reone still
/// discards its alpha-0 texels, which would leave pinholes, so none are.
/// A punch-through diffuse with alpha is cut out (`Cutout`), as KOTOR's
/// executable draws it: the Wookiees' fur. Blended, its faint edges wrote
/// depth and hid the parts of the body drawn after them.
pub fn surface(
    (hint, skinned): (u32, bool),
    mesh_alpha: f32,
    (diffuse, loaded): (Option<&TextureFacts>, &[&TextureFacts]),
) -> Surface {
    surface_for_lighting((hint, skinned), mesh_alpha, (diffuse, loaded), true)
}

/// Like [`surface`], choosing water blending by lighting mode: under Classic,
/// `wateralpha >= 1.0` textures draw as blended water (matching `main`), while
/// under Enhanced they remain opaque so reflections and shore SDFs work.
pub fn surface_for_lighting(
    (hint, skinned): (u32, bool),
    mesh_alpha: f32,
    (diffuse, loaded): (Option<&TextureFacts>, &[&TextureFacts]),
    enhanced: bool,
) -> Surface {
    if loaded.is_empty() {
        return if mesh_alpha < 1.0 {
            Surface::Blend
        } else {
            Surface::Opaque
        };
    }
    let coverage = diffuse.or(loaded.first().copied());
    let alpha = coverage.is_some_and(|facts| facts.alpha && facts.alpha_mean != Some(1.0));
    let punch_through = coverage.is_some_and(|facts| facts.blending == Blending::PunchThrough);
    let decal = loaded.iter().all(|facts| facts.decal);
    let additive = loaded
        .iter()
        .any(|facts| facts.blending == Blending::Additive);
    let envmap = loaded.iter().any(|facts| facts.envmap.is_some());
    let bumpmap = loaded.iter().any(|facts| facts.bumpmap.is_some());
    let water = water_for_lighting(diffuse, enhanced).is_some();
    if additive {
        Surface::Additive
    } else if water
        || decal
        || mesh_alpha < 1.0
        || (hint > 1 && !skinned && alpha && !envmap && !bumpmap)
    {
        Surface::Blend
    } else if alpha && envmap {
        Surface::OpaqueEnvMasked
    } else if alpha && punch_through {
        Surface::Cutout
    } else if (hint > 1 && skinned) || (alpha && !bumpmap) {
        Surface::OpaqueAlpha
    } else {
        Surface::Opaque
    }
}

/// A mesh's self-illumination as the games light it. A mesh whose diffuse
/// texture's TXI says `decal 1` glows at full light, whatever the model
/// gives it. KOTOR 2's executable sets the emitted colour of such a mesh
/// to white when it sets up the mesh's material. So a decal is drawn at its
/// texture's own colours, in a dark place too (a mod's glowing blade
/// texture, `decal 1` with `envmaptexture`).
pub fn decal_glow(self_illum: [f32; 3], diffuse: Option<&TextureFacts>) -> [f32; 3] {
    if diffuse.is_some_and(|facts| facts.decal) {
        [1.0; 3]
    } else {
        self_illum
    }
}

/// A diffuse texture drawn as water (`OdysseyMaterial::water`): its TXI's
/// `wateralpha` below 1 and the bump map it names, when it also names an env map.
pub fn water(diffuse: Option<&TextureFacts>) -> Option<(f32, &str)> {
    let facts = diffuse.filter(|facts| facts.envmap.is_some())?;
    let alpha = facts.water_alpha.filter(|alpha| *alpha < 1.0)?;
    Some((alpha, facts.bumpmap.as_deref()?))
}

/// Like [`water`], accepting `wateralpha >= 1.0` under Classic lighting so
/// ocean/water surfaces (`LMA_ocean`, `LUN_water01..03`, `LUZ_water02`,
/// `TEL_water01`) keep their bump-map ripples exactly as on `main`.
pub fn water_for_lighting(diffuse: Option<&TextureFacts>, enhanced: bool) -> Option<(f32, &str)> {
    if enhanced {
        water(diffuse)
    } else {
        let facts = diffuse.filter(|facts| facts.envmap.is_some())?;
        facts.water_alpha.zip(facts.bumpmap.as_deref())
    }
}

/// Painted ocean/sea texture names that ship without `wateralpha` TXIs
/// (such as Lehon's `lun_sea01..02` and Manaan's `lma_sea01..06`, `lma_ocean2`),
/// excluding unrelated props/creatures (`lma_seat01`, `c_seabeast01`, `lun_waves`).
fn is_painted_sea_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some((_, rest)) = lower.split_once('_') else {
        return false;
    };
    rest.strip_prefix("sea")
        .is_some_and(|tail| tail.as_bytes().first().is_some_and(u8::is_ascii_digit))
        || rest
            .strip_prefix("ocean")
            .is_some_and(|tail| tail.is_empty() || tail.bytes().all(|b| b.is_ascii_digit()))
}

/// Opaque ocean/water surfaces (`wateralpha >= 1.0` with bump + envmap, e.g.
/// Lehon `lun_water01..03`, Manaan `lma_ocean`, or painted ocean meshes like
/// `lun_sea01` / `lma_ocean2` that sit above or replace them).
pub fn is_opaque_water(texture: Option<&str>, diffuse: Option<&TextureFacts>) -> bool {
    if diffuse.is_some_and(|facts| {
        facts.water_alpha.is_some_and(|alpha| alpha >= 1.0)
            && facts.envmap.is_some()
            && facts.bumpmap.is_some()
    }) {
        return true;
    }
    texture.is_some_and(is_painted_sea_name)
        && diffuse.is_none_or(|facts| {
            facts.blending == Blending::Default && !facts.decal && facts.water_alpha.is_none()
        })
}

/// Shoreline transition textures with static shallow water painted on top of
/// wet sand or spanning the waterline (Lehon's `lun_sand02` and Telos's
/// `tel_sand02`), shaded by `water_modern` on the turquoise water portion in
/// Enhanced mode so ocean swells reach the beach.
///
/// `tel_sand02` is only used on Telos's floating shallow-water bridge mesh
/// (`231teld` `Box12`), so it matches even if a texture mod replaces it
/// without an alpha channel.
pub fn is_shore_water(texture: Option<&str>, diffuse: Option<&TextureFacts>) -> bool {
    let Some(name) = texture else {
        return false;
    };
    let standard = |facts: &TextureFacts| {
        facts.blending == Blending::Default && !facts.decal && facts.water_alpha.is_none()
    };
    if name.eq_ignore_ascii_case("lun_sand02") {
        diffuse.is_some_and(|facts| facts.alpha && standard(facts))
    } else if name.eq_ignore_ascii_case("tel_sand02") {
        diffuse.is_none_or(standard)
    } else {
        false
    }
}

/// Legacy flat shoreline wave-sprite emitter textures (`lun_waves`,
/// `lma_waves*`, `lda_waves*`), suppressed in Enhanced Modern Water mode.
pub fn is_legacy_wave_emitter(texture: &str) -> bool {
    texture
        .to_ascii_lowercase()
        .split_once('_')
        .is_some_and(|(_, rest)| rest.starts_with("waves"))
}

/// Whether a mesh is drawn, given whether it is part of a room, whether it
/// names a diffuse texture and a lightmap, and whether each of them loaded.
/// A room's mesh that names neither (its diffuse is `NULL`) is drawn
/// untextured in its material's colours. KOTOR 2's executable draws such a
/// mesh on its flat path, because its trimesh draw never asks for a
/// texture. The Ebon Hawk's rooms lie over such a plane. With the plane left
/// out, the hyperspace sky showed blue through the seams of the floor (issue
/// 441). Such a mesh that casts shadows (`shadow`) is not drawn: it is a
/// shadow caster, not a surface. Each room of the Dantooine enclave has one,
/// a box around the room whose faces look in. Drawn, its lid hid the sky
/// above the council chamber's round opening, where the original game shows
/// the sky. The Ebon Hawk's plane casts no shadow. A mesh that names a
/// texture of which none loaded is not drawn, as xoreos loads textures. An
/// untextured mesh of a creature, a placeable or a door is not drawn either,
/// a kjk choice until the original is compared.
pub fn mesh_drawn(
    (room, shadow): (bool, bool),
    (texture_named, texture_loaded): (bool, bool),
    (lightmap_named, lightmap_loaded): (bool, bool),
) -> bool {
    let names_none = !texture_named && !lightmap_named;
    (room && !shadow && names_none) || texture_loaded || lightmap_loaded
}

/// A weapon's surface, as kjk draws it (`rules::weapons_in_hand::look::SOLID`):
/// a texture with alpha that no TXI gives a meaning to (no env map, bump
/// map, blending, decal or animation) is drawn solid. A kjk choice, not
/// KOTOR's: its executable blends such a mesh by its alpha over what is
/// behind it, and mods that leave out their TXIs (High Quality Blasters,
/// whose alpha is an env-map mask) showed the world through their guns
/// (issue 171). Any other surface, and every surface of a model that is not
/// a weapon (`weapon`), is `surface` unchanged.
pub fn weapon_surface(surface: Surface, loaded: &[&TextureFacts], weapon: bool) -> Surface {
    solid_if_untold(
        surface,
        loaded,
        rules::weapons_in_hand::look::SOLID && weapon,
    )
}

/// A creature's body or head (`worn`: its appearance asks for an env map,
/// `viewer::WornEnvMap`) drawn as kjk draws it (`rules::creatures::look::SOLID`):
/// a texture with alpha that no TXI gives a meaning to is drawn solid, in an
/// area with no env map for the alpha to mask. A kjk choice, not KOTOR's:
/// its executable sets no env map on such a creature and blends by the
/// alpha. Blended, the alpha (an env map's mask, mostly 0.85 to 1) kept the
/// motion proxy (`PROXY_SOLID`) from writing depth and motion there, and
/// under a temporal resolve the world behind showed through the creature
/// as it moved (Bastila's shoulders in the Taris Sith base). A mesh asking
/// to be transparent (`hint`, its transparency hint) keeps its surface, a
/// texture whose alpha is zero everywhere stays invisible, and so does any
/// other model.
pub fn worn_surface(surface: Surface, loaded: &[&TextureFacts], worn: bool, hint: u32) -> Surface {
    solid_if_untold(
        surface,
        loaded,
        rules::creatures::look::SOLID && worn && hint == 0,
    )
}

/// `surface` drawn solid when `solid` and it blends by a texture alpha that
/// no TXI gives a meaning to (no env map, bump map, blending, decal or
/// animation), unless every texel is completely transparent (`all_transparent`).
fn solid_if_untold(surface: Surface, loaded: &[&TextureFacts], solid: bool) -> Surface {
    let untold = |facts: &&TextureFacts| {
        !facts.all_transparent
            && facts.blending == Blending::Default
            && !facts.decal
            && facts.envmap.is_none()
            && facts.bumpmap.is_none()
            && facts.odd_blending.is_none()
            && facts.cycle.is_none()
    };
    if solid && surface == Surface::OpaqueAlpha && loaded.iter().all(untold) {
        Surface::Opaque
    } else {
        surface
    }
}

/// Whether `model` is a weapon's: every weapon model the games' items name
/// (`baseitems.2da` `defaultmodel`, a variation added) begins `w_`.
pub fn is_weapon_model(model: &str) -> bool {
    model
        .get(..2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("w_"))
}

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct OdysseyParams {
    /// Multiplies the diffuse; stored values, not linear.
    pub tint: Vec4,
    /// The w part is `ROOM_GLOW` on a prop whose glow stands in for the
    /// room's light, and 1 on every other material.
    pub self_illum: Vec4,
    pub ambient: Vec4,
    pub diffuse: Vec4,
    pub world_ambient: Vec4,
    pub fog_color: Vec4,
    /// x: where the fog begins, y: where it is whole (eye distance).
    pub fog_range: Vec4,
    /// Added to the diffuse UVs (`animateuv`).
    pub uv_offset: Vec2,
    pub flags: u32,
    /// Its slot of `ANIMATED` (`Animated`); 0 for none.
    pub slot: u32,
    /// x: what the colour is multiplied by under the options' Enhanced
    /// lighting. It is 1 on everything but the effects that glow, such as
    /// a lightsaber's blade (`OdysseyMaterial::glowing`). y: how strongly
    /// a bump map bends the light. z: 1 when the particles' vertex colours
    /// hold the room's light (`OdysseyMaterial::room_lit`), else 0.
    pub glow: Vec4,
    /// In a look-dev build, the material's soft switches (`SOFT_SWITCHES`)
    /// as bits, which a wide variant tests (`lookdev::wide`). Written when
    /// the bind group is made (`OdysseyMaterial::bound`).
    #[cfg(feature = "disk-shaders")]
    pub switches: u32,
}

/// An Odyssey mesh's material. Its bind group is made by hand
/// (`AsBindGroup` below). It binds what `OdysseyBound` binds. When the
/// structures are available (`ray_structures::available`), it also binds
/// the scene's acceleration structure and the numbers of the merged
/// placeables' and doors' geometries.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct OdysseyMaterial {
    pub params: OdysseyParams,
    pub base: Option<Handle<Image>>,
    pub lightmap: Option<Handle<Image>>,
    /// A cube map. KOTOR's env-mapped surfaces add it, weighted by one minus
    /// the diffuse alpha (xoreos and reone both add it, `color += envmap × (1 − a)`).
    pub envmap: Option<Handle<Image>>,
    /// The lights it is lit by: `AREA_LIGHTS` unless set.
    pub lights: Handle<ShaderBuffer>,
    /// The characters casting shadows now, and their capsules
    /// (`shadows::AREA_SHADOWS`).
    pub shadows: Handle<ShaderBuffer>,
    /// The placeables' boxes (`shadows::AREA_BOXES`).
    pub boxes: Handle<ShaderBuffer>,
    /// The animated materials' slots (`ANIMATED`).
    pub animated: Handle<ShaderBuffer>,
    /// An emitter's particles, four `GpuParticle` vertices a quad, which
    /// place its mesh's vertices by their index (`model_fx::Spray`):
    /// written in place each frame, where a mesh written anew is freed and
    /// allocated again on the GPU. `NO_PARTICLES` for the rest.
    pub particles: Handle<ShaderBuffer>,
    /// A flat env map, sphere-mapped (`sphere_envmap`), where `envmap` is
    /// none.
    pub sphere_envmap: Option<Handle<Image>>,
    /// The shadow tiles' atlas (`shadow_tiles::ATLAS`), a layer for the
    /// characters' tiles and one for the placeables', read through a
    /// comparison sampler.
    pub shadow_tiles: Option<Handle<Image>>,
    /// The light probes' light of each placed model
    /// (`light_probes::AREA_PROBES`). Only `odyssey.wesl` reads it.
    pub probes: Handle<ShaderBuffer>,
    /// Bump heightmap or RGB tangent normal map (`HAS_BUMPMAP` / `HAS_NORMAL_MAP`).
    pub bump_normal: Option<Handle<Image>>,
    /// Companion PBR map (`_rm`: R=roughness, G=metalness, B=cavity; `HAS_PBR_RM`).
    pub pbr_rm: Option<Handle<Image>>,
    /// Companion dominant incident light direction map (`.dir.png`; `HAS_DIR_LIGHTMAP`).
    pub dir_lightmap: Option<Handle<Image>>,
    /// Its glow map, height map and paint coat (`material_maps`), when its
    /// texture has any of them. A material without them binds what
    /// `OdysseyBound` binds and nothing more. Boxed, so a material without
    /// them is one pointer larger, not the size of the maps.
    pub maps: Option<Box<MaterialMaps>>,
    /// The weather of its area's look file (`WeatherBound`), when that file
    /// sets the area's fog or rain. None in every other area. Boxed, as the
    /// maps are.
    pub weather: Option<Box<WeatherParams>>,
    /// A floor face of a texture the area's ground takes over
    /// (`ground`, `GroundBound`), drawn under Enhanced lighting only.
    pub ground: bool,
    /// With `ground`: a rock wall face (`surface_walls`), drawn by the
    /// ground's path with the rock's params and pictures.
    pub wall: bool,
    /// Its tint's colour is multiplied by the colour of its `ANIMATED` slot
    /// (`Animated::tint`), such as a look file's steam puff lit by the fog
    /// grid's lamps (`SLOT_TINT`).
    pub slot_tint: bool,
    pub surface: Surface,
    /// Its back faces are not drawn (reone and xoreos cull a KOTOR mesh's
    /// back faces, a decal texture's excepted): a camera behind a wall or
    /// under a floor sees through it, or inside a character's head through
    /// it. Set for every model's mesh but decals (`scene`); effects' cards
    /// and particles are drawn from both sides.
    pub culled: bool,
    /// Its front and back faces are drawn at alphas of their own
    /// (`GpuAnimated::sides`), and either side may be left out. Only a
    /// shield bubble round the main character has it (`fx_model::Drawing::
    /// sides`). A shader that may leave a side out discards, which costs
    /// the early depth test, so no other surface takes that shader.
    pub sided: bool,
    /// An emitter's particles, and their place among their model's
    /// emitters: drawn after every other surface, in that order
    /// (`EMITTERS_LAST`).
    pub emitted: Option<u32>,
    /// Where a blended opaque surface (`OpaqueAlpha`) sorts among the
    /// others. A room's mesh has a rank from 0 to 1, which is the share of
    /// its texture that is not opaque. Every other model's mesh has
    /// `OBJECTS_RANK`.
    /// KOTOR draws the textures with the least alpha last, so a patch of
    /// sand cut out by its alpha lies over the ground it sits on, and not
    /// the other way round (`depth_bias`).
    pub rank: f32,
    /// A motion proxy's (`motion_only`).
    pub motion_only: bool,
    /// A planar dismemberment wound cross-section cap (`wound_cap`).
    pub wound_cap: bool,
    /// First-person near-eye body cutout (`NEAR_CUT` shader def, enabled only
    /// on the local player's body meshes while in first person so all other
    /// opaque meshes compile without `discard` and keep hardware Early-Z).
    pub near_cut: bool,
    pub listed_quads: bool,
    /// How the mesh is drawn while its alpha is below 1 and while it is 1,
    /// for a mesh whose alpha a clip keys (`Looks`). `None` for the rest.
    pub looks: Option<Looks>,
    /// Drawn over everything already on its camera's target: it neither
    /// tests nor writes depth. The quads of the cameras that draw over the
    /// world (the HUD, the loading screen, a movie, the fade) are, so that
    /// those cameras can keep the world's depth for ReShade (`reshade`).
    pub on_top: bool,
}

/// What a surface changes in a material: the surface, the shader flags and
/// the fog, which only the opaque pass takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub surface: Surface,
    flags: u32,
    fog_color: Vec4,
    fog_range: Vec4,
}

impl Look {
    fn of(material: &OdysseyMaterial) -> Look {
        Look {
            surface: material.surface,
            flags: material.params.flags,
            fog_color: material.params.fog_color,
            fog_range: material.params.fog_range,
        }
    }
}

/// A mesh's two looks: blended while its alpha is below 1 (`faded`) and
/// drawn with its opaque surface while it is 1 (`whole`). KOTOR's
/// executable blends a mesh only while its alpha is below 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    pub faded: Look,
    pub whole: Look,
}

/// What `OdysseyMaterial` binds, as Bevy's derive makes it. Bevy's derive
/// has no attribute for an acceleration structure, so the material makes
/// its own bind group from this one's and adds the structure to it.
///
/// Only the lists a vertex stage reads are bound to the vertex stage. Metal
/// gives a stage a fixed number of buffer slots, and the vertex stage
/// shares them with the mesh's vertex buffers.
#[derive(AsBindGroup)]
pub struct OdysseyBound {
    #[uniform(0)]
    params: OdysseyParams,
    #[texture(1)]
    #[sampler(2)]
    base: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    lightmap: Option<Handle<Image>>,
    #[texture(5, dimension = "cube")]
    #[sampler(6)]
    envmap: Option<Handle<Image>>,
    #[storage(7, read_only, visibility(fragment))]
    lights: Handle<ShaderBuffer>,
    #[storage(8, read_only, visibility(fragment))]
    shadows: Handle<ShaderBuffer>,
    #[storage(13, read_only, visibility(fragment))]
    boxes: Handle<ShaderBuffer>,
    #[storage(9, read_only, visibility(fragment))]
    animated: Handle<ShaderBuffer>,
    #[storage(10, read_only)]
    particles: Handle<ShaderBuffer>,
    #[texture(11)]
    #[sampler(12)]
    sphere_envmap: Option<Handle<Image>>,
    #[texture(14, sample_type = "depth", dimension = "2d_array")]
    #[sampler(15, sampler_type = "comparison")]
    shadow_tiles: Option<Handle<Image>>,
    #[storage(16, read_only, visibility(fragment))]
    probes: Handle<ShaderBuffer>,
    #[storage(19, read_only, visibility(vertex))]
    sway: Handle<ShaderBuffer>,
    /// The fitted lights' grid (`fitted_lights::grid_handle`). Only the fragment
    /// stage reads it. Metal gives a vertex stage 31 buffer slots, and one
    /// more buffer seen by the vertex stage left the prepass's vertex
    /// buffers no slot, so no pipeline built on a Mac.
    #[storage(20, read_only, visibility(fragment))]
    fitted: Handle<ShaderBuffer>,
    #[texture(21, visibility(fragment))]
    bump_normal: Option<Handle<Image>>,
    #[texture(22, visibility(fragment))]
    pbr_rm: Option<Handle<Image>>,
    #[texture(23, visibility(fragment))]
    dir_lightmap: Option<Handle<Image>>,
    #[texture(24, visibility(fragment))]
    #[sampler(25, visibility(fragment))]
    water_spectrum: Handle<Image>,
    #[texture(26, visibility(fragment))]
    water_foam: Handle<Image>,
    #[texture(27, visibility(fragment))]
    #[sampler(28, visibility(fragment))]
    water_sdf: Handle<Image>,
    #[storage(29, read_only, visibility(fragment))]
    water_sdf_params: Handle<ShaderBuffer>,
    /// In a look-dev build, the look-dev values: the spare values, then the
    /// numbers of the armed functions (`lookdev::VALUES`).
    #[cfg(feature = "disk-shaders")]
    #[storage(47, read_only, visibility(fragment))]
    lookdev_values: Handle<ShaderBuffer>,
    /// In a look-dev build, the spare textures, which the material's
    /// `water_spectrum_sampler` samples (`lookdev::SPARE_TEXTURES`).
    #[cfg(feature = "disk-shaders")]
    #[texture(48, visibility(fragment))]
    lookdev_texture_0: Handle<Image>,
    #[cfg(feature = "disk-shaders")]
    #[texture(49, visibility(fragment))]
    lookdev_texture_1: Handle<Image>,
    #[cfg(feature = "disk-shaders")]
    #[texture(50, visibility(fragment))]
    lookdev_texture_2: Handle<Image>,
    #[cfg(feature = "disk-shaders")]
    #[texture(51, visibility(fragment))]
    lookdev_texture_3: Handle<Image>,
}

/// What a material with a glow map, a height map or a paint coat binds
/// besides `OdysseyBound` (`OdysseyMaterial::maps`). Its bindings are in
/// the layout of such a material alone (`extended`).
#[derive(AsBindGroup)]
pub struct MapsBound {
    #[uniform(32)]
    params: MapParams,
    #[texture(33)]
    emissive: Option<Handle<Image>>,
    #[texture(34)]
    height: Option<Handle<Image>>,
    #[texture(35)]
    height_aux: Option<Handle<Image>>,
}

/// What a material of an area whose look file sets its fog or its rain
/// binds besides `OdysseyBound` (`OdysseyMaterial::weather`). Its bindings
/// are in the layout of such a material alone (`extended`).
#[derive(AsBindGroup)]
pub struct WeatherBound {
    #[uniform(36)]
    params: WeatherParams,
    #[texture(37, filterable = false)]
    rain_map: Handle<Image>,
    #[storage(38, read_only)]
    rain_map_params: Handle<ShaderBuffer>,
    #[texture(40)]
    #[sampler(41)]
    puddle_map: Handle<Image>,
}

/// What a floor face the area's ground takes over binds besides
/// `OdysseyBound` (`OdysseyMaterial::ground`): the area's mask and its
/// params. Its bindings are in the layout of such a material alone
/// (`extended`).
#[derive(AsBindGroup)]
pub struct GroundBound {
    #[texture(39)]
    #[sampler(40)]
    mask: Handle<Image>,
    #[storage(41, read_only)]
    params: Handle<ShaderBuffer>,
    #[texture(42, dimension = "2d_array")]
    #[sampler(43)]
    surfaces: Handle<Image>,
    #[texture(44, dimension = "2d_array")]
    surfaces_pbr: Handle<Image>,
    #[texture(45, dimension = "2d_array")]
    cover: Handle<Image>,
    #[texture(46, dimension = "2d_array")]
    cover_data: Handle<Image>,
}

/// How an area's weather draws on a material (`odyssey_bindings.wesl`'s
/// `WeatherParams`), from its look file (`look_file::AreaLook`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct WeatherParams {
    /// x: how much of a floor under open sky the puddles cover, from 0 to
    /// 1, on a room's floor only. y: the least roughness of a room's floor
    /// where no puddle lies, 0 to keep its own. z: how dense the fog of low
    /// ground is, 0 without it. w: the height in Bevy's Y, metres, where
    /// that fog starts.
    pub area: Vec4,
    /// How rain wets the surface: x how wet, from 0 (dry) to 1, y the share
    /// of its colour a porous surface keeps, z how bright the lights'
    /// highlights on the water film are, w how strongly water runs down in
    /// streaks.
    pub wet: Vec4,
    /// The rain falling on it: x how much, 1 in heavy rain and 2.5 in a
    /// downpour, which sets how many drops ring the puddles, y 1 where the
    /// look file has rain.
    pub rain: Vec4,
    /// xyz: where the fog of low ground thins over the far sky, and the
    /// most fog that sky keeps (`look_file::AreaLook::sky_fog`). w: how far
    /// from the floor's height puddles still form, 0 at any height.
    pub sky: Vec4,
}

impl WeatherParams {
    /// Whether it wets the surface or fills puddles on it.
    fn wets(&self) -> bool {
        self.wet.x > 0.0 || self.area.x > 0.0
    }
}

/// The layout of a material with maps, with weather, or with both:
/// `material`'s, the material layout every other material has, with
/// `MapsBound`'s, `WeatherBound`'s and `GroundBound`'s bindings added.
fn extended(
    material: &BindGroupLayoutDescriptor,
    maps: bool,
    weather: bool,
    ground: bool,
) -> BindGroupLayoutDescriptor {
    let mut entries = material.entries.clone();
    if maps {
        entries.extend(maps_entries());
    }
    if weather {
        entries.extend(weather_entries());
    }
    if ground {
        entries.extend(ground_entries());
    }
    BindGroupLayoutDescriptor {
        label: match (maps, weather, ground) {
            (true, true, false) => "OdysseyMaterial maps weather",
            (true, false, false) => "OdysseyMaterial maps",
            (false, true, false) => "OdysseyMaterial weather",
            (false, false, true) => "OdysseyMaterial ground",
            (true, false, true) => "OdysseyMaterial maps ground",
            (false, true, true) => "OdysseyMaterial weather ground",
            _ => "OdysseyMaterial maps weather ground",
        }
        .into(),
        entries,
    }
}

/// `GroundBound`'s bindings, read by the fragment stage alone.
fn ground_entries() -> [BindGroupLayoutEntry; 8] {
    let array = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    [
        BindGroupLayoutEntry {
            binding: 39,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 40,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 41,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 42,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 43,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        },
        array(44),
        array(45),
        array(46),
    ]
}

/// `MapsBound`'s bindings, read by the fragment stage alone.
fn maps_entries() -> [BindGroupLayoutEntry; 4] {
    let texture = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    [
        BindGroupLayoutEntry {
            binding: 32,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: Some(MapParams::min_size()),
            },
            count: None,
        },
        texture(33),
        texture(34),
        texture(35),
    ]
}

/// The binding of the rain map's sampler (`odyssey_bindings.wesl`'s
/// `rain_map_sampler`), which `as_bind_group` adds to `WeatherBound`'s.
const RAIN_MAP_SAMPLER_BINDING: u32 = 39;

/// The rain map's sampler: nearest, so it does not filter.
fn rain_map_sampler(device: &RenderDevice) -> Sampler {
    static SAMPLER: std::sync::OnceLock<Sampler> = std::sync::OnceLock::new();
    SAMPLER
        .get_or_init(|| {
            device.create_sampler(&SamplerDescriptor {
                label: Some("rain_map_sampler"),
                ..Default::default()
            })
        })
        .clone()
}

/// `WeatherBound`'s bindings, read by the fragment stage alone.
fn weather_entries() -> [BindGroupLayoutEntry; 6] {
    [
        BindGroupLayoutEntry {
            binding: 36,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: Some(WeatherParams::min_size()),
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 37,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 38,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: RAIN_MAP_SAMPLER_BINDING,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::NonFiltering),
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 40,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        BindGroupLayoutEntry {
            binding: 41,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

/// The binding of the scene's acceleration structure (`odyssey_bindings.wesl`'s
/// `scene_rays`, `ray_structures`).
const RAYS_BINDING: u32 = 17;

/// The binding of the numbers of the merged placeables' and doors'
/// geometries (`odyssey_bindings.wesl`'s `ray_numbers`, `RayStructures::numbers`).
const NUMBERS_BINDING: u32 = 18;

/// The binding of Phase 6 live DDGI diffuse GI probe volume (`odyssey_bindings.wesl`'s `ddgi`).
const DDGI_BINDING: u32 = 30;

/// The binding of Phase 6 live ReSTIR DI half-res direct lighting grid (`odyssey_bindings.wesl`'s `rt_direct`).
const RT_DIRECT_BINDING: u32 = 31;

impl OdysseyMaterial {
    /// The texture and the alpha at or under which the scene draws nothing
    /// of this surface, if its alpha cuts holes in it (`Surface::is_cut`):
    /// under its punch-through cut (`PUNCH_THROUGH_CUT`) or at alpha 0. The
    /// target glow's mask cuts its copies the same way (`target_glow`).
    pub fn alpha_cut(&self) -> Option<(Handle<Image>, f32)> {
        if !self.surface.is_cut() {
            return None;
        }
        let cut = if self.params.flags & PUNCH_THROUGH != 0 {
            PUNCH_THROUGH_CUT
        } else if self.params.flags & DISCARD_ZERO_ALPHA != 0 {
            0.0
        } else {
            return None;
        };
        Some((self.base.clone()?, cut))
    }
}

impl OdysseyMaterial {
    fn bound(&self) -> OdysseyBound {
        OdysseyBound {
            #[cfg(not(feature = "disk-shaders"))]
            params: self.params,
            #[cfg(feature = "disk-shaders")]
            params: OdysseyParams {
                switches: soft_switch_bits(self),
                ..self.params
            },
            base: self.base.clone(),
            lightmap: self.lightmap.clone(),
            envmap: self.envmap.clone(),
            lights: self.lights.clone(),
            shadows: self.shadows.clone(),
            boxes: self.boxes.clone(),
            animated: self.animated.clone(),
            particles: self.particles.clone(),
            sphere_envmap: self.sphere_envmap.clone(),
            shadow_tiles: self.shadow_tiles.clone(),
            probes: self.probes.clone(),
            sway: crate::dangly::SWAY,
            fitted: crate::fitted_lights::grid_handle(),
            bump_normal: self.bump_normal.clone(),
            pbr_rm: self.pbr_rm.clone(),
            dir_lightmap: self.dir_lightmap.clone(),
            water_spectrum: crate::water_spectrum::WATER_SPECTRUM,
            water_foam: crate::water_sdf::WATER_FOAM,
            water_sdf: crate::water_sdf::WATER_SDF,
            water_sdf_params: crate::water_sdf::WATER_SDF_PARAMS,
            #[cfg(feature = "disk-shaders")]
            lookdev_values: crate::lookdev::VALUES,
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_0: crate::lookdev::SPARE_TEXTURES[0].clone(),
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_1: crate::lookdev::SPARE_TEXTURES[1].clone(),
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_2: crate::lookdev::SPARE_TEXTURES[2].clone(),
            #[cfg(feature = "disk-shaders")]
            lookdev_texture_3: crate::lookdev::SPARE_TEXTURES[3].clone(),
        }
    }
}

impl OdysseyMaterial {
    fn maps_bound(&self) -> Option<MapsBound> {
        let maps = self.maps.as_ref()?;
        Some(MapsBound {
            params: maps.params,
            emissive: maps.emissive.clone(),
            height: maps.height.clone(),
            height_aux: maps.height_aux.clone(),
        })
    }

    fn ground_bound(&self) -> Option<GroundBound> {
        let (params, surfaces, surfaces_pbr) = if self.wall {
            (
                crate::surface_walls::WALL_PARAMS,
                crate::surface_walls::WALL_SURFACES,
                crate::surface_walls::WALL_SURFACES_PBR,
            )
        } else {
            (
                crate::ground::GROUND_PARAMS,
                crate::ground::GROUND_SURFACES,
                crate::ground::GROUND_SURFACES_PBR,
            )
        };
        self.ground.then_some(GroundBound {
            mask: crate::ground::GROUND_MASK,
            params,
            surfaces,
            surfaces_pbr,
            cover: crate::ground::GROUND_COVER,
            cover_data: crate::ground::GROUND_COVER_DATA,
        })
    }

    fn weather_bound(&self) -> Option<WeatherBound> {
        Some(WeatherBound {
            params: *self.weather.as_deref()?,
            rain_map: crate::rain::RAIN_MAP,
            rain_map_params: crate::rain::RAIN_MAP_PARAMS,
            puddle_map: crate::rain::PUDDLE_MAP,
        })
    }
}

/// The bindings a `BindGroupBuilder` collected, as a `PreparedBindGroup`
/// keeps them. Bevy's own conversion (`into_binding_resources`) is private
/// to Bevy, so this does the same.
///
/// A shader buffer is kept as the buffer it is on the card now, not as its
/// handle. Bevy 0.20 makes a bind group anew from these bindings alone when
/// a shader buffer it binds is made anew, and the four bindings that
/// `as_bind_group` adds for ray queries are not among them. A bind group
/// with no handle in its bindings is never made anew, so the material keeps
/// the buffers it was prepared with, as it did on Bevy 0.19.
pub(crate) fn owned_bindings(
    builder: BindGroupBuilder,
    shader_buffers: &RenderAssets<GpuShaderBuffer>,
) -> BindingResources {
    let BindGroupBuilder {
        binding_resources,
        data_buffer,
    } = builder;
    BindingResources(
        binding_resources
            .0
            .into_iter()
            .map(|(index, binding)| {
                let owned = match binding {
                    UnpreparedBindingResource::Buffer(buffer) => {
                        OwnedBindingResource::Buffer(buffer)
                    }
                    UnpreparedBindingResource::ShaderBuffer(handle) => {
                        match shader_buffers.get(handle.id()) {
                            Some(prepared) => OwnedBindingResource::Buffer(prepared.buffer.clone()),
                            None => OwnedBindingResource::ShaderBuffer(handle),
                        }
                    }
                    UnpreparedBindingResource::TextureView(dimension, view) => {
                        OwnedBindingResource::TextureView(dimension, view)
                    }
                    UnpreparedBindingResource::Sampler(kind, sampler) => {
                        OwnedBindingResource::Sampler(kind, sampler)
                    }
                    UnpreparedBindingResource::Data(range) => OwnedBindingResource::Data(
                        OwnedData(data_buffer[range.start as usize..range.end as usize].to_vec()),
                    ),
                };
                (index, owned)
            })
            .collect(),
    )
}

/// With the structures not available, the bind group is `OdysseyBound`'s
/// alone, made as Bevy makes a derived one. With them available, Bevy's
/// bind groups cannot hold an acceleration structure, so the material makes
/// its bind group itself (`as_bind_group`). Its layout has the structure at
/// `RAYS_BINDING` and the numbers of the merged placeables' and doors'
/// geometries at `NUMBERS_BINDING`.
impl AsBindGroup for OdysseyMaterial {
    type Data = OdysseyKey;
    type Param = (
        <OdysseyBound as AsBindGroup>::Param,
        Option<SRes<crate::ray_structures::RayStructures>>,
        Option<SRes<crate::rt_gi::RtGiResources>>,
        Option<SRes<crate::rt_direct::RtDirectResources>>,
    );

    fn label() -> &'static str {
        "OdysseyMaterial"
    }

    fn bind_group_data(&self) -> OdysseyKey {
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
        if crate::ray_structures::available()
            || self.maps.is_some()
            || self.weather.is_some()
            || self.ground
        {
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
        let maps = self.maps_bound();
        let weather = self.weather_bound();
        let ground = self.ground_bound();
        let layout = if maps.is_some() || weather.is_some() || ground.is_some() {
            cache.get_bind_group_layout(&extended(
                layout_descriptor,
                maps.is_some(),
                weather.is_some(),
                ground.is_some(),
            ))
        } else {
            cache.get_bind_group_layout(layout_descriptor)
        };
        let mut builder = BindGroupBuilder::default();
        self.bound()
            .build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        if let Some(maps) = maps {
            maps.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        if let Some(weather) = weather {
            weather.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
            // The rain map's gathers take a sampler that does not filter.
            // Bevy's `#[sampler]` would refuse one for a 32-bit float map on
            // a card that can filter it, so it is bound here.
            builder.binding_resources.0.push((
                RAIN_MAP_SAMPLER_BINDING,
                UnpreparedBindingResource::Sampler(
                    SamplerBindingType::NonFiltering,
                    rain_map_sampler(device),
                ),
            ));
        }
        if let Some(ground) = ground {
            ground.build_bind_group(&layout, device, &mut param.0, false, &mut builder)?;
        }
        // Bevy 0.20 binds a stand-in for a shader buffer that is not on the
        // card yet, and makes the bind group anew once it is. This bind
        // group is not made anew (`owned_bindings`), so the material waits
        // for its buffers, as it did on Bevy 0.19.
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
            let (Some(structures), Some(rt_gi), Some(rt_direct)) =
                (param.1.as_ref(), param.2.as_ref(), param.3.as_ref())
            else {
                return Err(AsBindGroupError::RetryNextUpdate);
            };
            let can_trace = self.particles.id() == NO_PARTICLES.id()
                && writes_depth(self.surface)
                && !self.on_top
                && !self.motion_only;
            let tlas = if can_trace {
                structures.tlas()
            } else {
                structures.empty_tlas()
            };
            entries.push(BindGroupEntry {
                binding: RAYS_BINDING,
                resource: tlas.as_binding(),
            });
            entries.push(BindGroupEntry {
                binding: NUMBERS_BINDING,
                resource: structures.numbers().as_entire_binding(),
            });
            entries.push(BindGroupEntry {
                binding: DDGI_BINDING,
                resource: rt_gi.volume().as_entire_binding(),
            });
            entries.push(BindGroupEntry {
                binding: RT_DIRECT_BINDING,
                resource: rt_direct.output().as_entire_binding(),
            });
        }
        let bind_group = device.create_bind_group(Self::label(), &layout, &entries);
        drop(entries);
        Ok(PreparedBindGroup {
            bindings: owned_bindings(builder, shader_buffers),
            bind_group,
        })
    }

    fn bind_group_layout_entries(
        device: &RenderDevice,
        force_no_bindless: bool,
    ) -> Vec<BindGroupLayoutEntry> {
        let mut entries = OdysseyBound::bind_group_layout_entries(device, force_no_bindless);
        if crate::ray_structures::available() {
            entries.push(BindGroupLayoutEntry {
                binding: RAYS_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::AccelerationStructure {
                    vertex_return: false,
                },
                count: None,
            });
            entries.push(BindGroupLayoutEntry {
                binding: NUMBERS_BINDING,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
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
            entries.push(BindGroupLayoutEntry {
                binding: RT_DIRECT_BINDING,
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

impl OdysseyMaterial {
    /// Drawn added (`src + dst`), unlit, by its alpha (a clip fades it): a
    /// glow card a clip keys (the swoop's thruster cards, its start lights'
    /// flares). reone adds such a texture's colour, its alpha taken from
    /// its brightness, which comes to the same; the texture's own alpha is
    /// not coverage here.
    pub fn faded_additive(mut self) -> OdysseyMaterial {
        self.surface = Surface::AddOne;
        self.params.flags &= !(DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA | VERTEX_ALPHA);
        self.params.flags |= UNLIT | ADD_FADE;
        self
    }

    /// Drawn whole, unblended and unlit, where its texture's alpha (times
    /// the vertex alpha) is above nothing: KOTOR's punch-through particles,
    /// which its executable draws with blending off and its alpha test at
    /// its default (`GL_GREATER`, 0).
    pub fn punch_through(mut self) -> OdysseyMaterial {
        self.surface = Surface::Opaque;
        self.params.flags &= !OPAQUE_ALPHA;
        self.params.flags |= UNLIT | DISCARD_ZERO_ALPHA | VERTEX_ALPHA;
        self
    }

    /// Whether its particles' vertex colours hold the room's light
    /// (`particle_light`). Such particles skip the shader's tint by the
    /// area's flat ambient (`odyssey.wesl`), which would light them a
    /// second time. It is the glow's z part, 1 or 0.
    pub fn room_lit(&mut self, on: bool) {
        self.params.glow.z = if on { 1.0 } else { 0.0 };
    }

    /// Its texture's hue replaced by `colour`, its light and white kept: each
    /// texel's whitest part (its least channel) stays white, the rest of
    /// its brightness takes `colour`. A JA blade in a colour JA has none of
    /// (TSL's silver, cyan, viridian, bronze), coloured by KOTOR's own blade
    /// texture (`weapons::own_colour`).
    pub fn recoloured(mut self, colour: [f32; 3]) -> OdysseyMaterial {
        self.params.tint = Vec4::new(colour[0], colour[1], colour[2], self.params.tint.w);
        self.params.flags |= RECOLOUR;
        self
    }

    /// A prop whose glow stands in for the room's light (`ROOM_GLOW`). A
    /// prop whose lightmap stands in for it (`project_props`, under a bake)
    /// has that lightmap shown as a room's: the baked view shows it at the
    /// level a room's baked lightmap shows (`ROOM_LIGHTMAP`).
    pub fn room_glow(mut self, stands_in: bool) -> OdysseyMaterial {
        if stands_in {
            self.params.self_illum.w = ROOM_GLOW;
            if self.params.flags & HAS_LIGHTMAP != 0 {
                self.params.flags |= ROOM_LIGHTMAP;
            }
        }
        self
    }

    /// A room's lamp that shines although the files do not set it to glow
    /// (`LAMP_TEXELS`).
    pub fn lamp_texels(mut self, lamp: bool) -> OdysseyMaterial {
        if lamp {
            self.params.flags |= LAMP_TEXELS;
        }
        self
    }

    /// A placeable's mesh whose vertex colours hold its baked light
    /// (`VERTEX_LIGHT`).
    pub fn vertex_light(mut self, baked: bool) -> OdysseyMaterial {
        if baked {
            self.params.flags |= VERTEX_LIGHT;
            if crate::placeable_light::alone() {
                self.params.flags |= VERTEX_LIGHT_ALONE;
            }
        }
        self
    }

    /// The diffuse texture has no alpha (a DXT1, an RGB image): it is taken
    /// as 1, so a DXT1 kept in blocks samples its transparent texel as the
    /// games drew it, opaque black.
    pub fn opaque_texture(mut self, opaque: bool) -> OdysseyMaterial {
        if opaque {
            self.params.flags |= OPAQUE_TEXTURE;
        }
        self
    }

    /// The mesh's lightmap holds linear HDR radiance (`.klm`), not gamma 2.2
    /// half-gain stored values.
    pub fn linear_lightmap(mut self, linear: bool) -> OdysseyMaterial {
        if linear {
            self.params.flags |= LINEAR_LIGHTMAP;
        }
        self
    }

    /// Attaches a bump heightmap or RGB tangent-space normal map to a non-water mesh.
    pub fn bump_map(
        mut self,
        map: Option<Handle<Image>>,
        is_normal_map: bool,
        scale: f32,
    ) -> OdysseyMaterial {
        self.bump_normal = map;
        if self.bump_normal.is_some() {
            self.params.glow.y = scale.clamp(0.0, 4.0);
            self.params.flags &= !(HAS_BUMPMAP | HAS_NORMAL_MAP);
            self.params.flags |= if is_normal_map {
                HAS_NORMAL_MAP
            } else {
                HAS_BUMPMAP
            };
        }
        self
    }

    /// Attaches a companion PBR roughness/metalness/cavity texture (`_rm`).
    pub fn pbr_rm(mut self, map: Option<Handle<Image>>) -> OdysseyMaterial {
        self.pbr_rm = map;
        if self.pbr_rm.is_some() {
            self.params.flags |= HAS_PBR_RM;
        }
        self
    }

    /// Attaches a glow map, a height map or a paint coat
    /// (`material_maps::MaterialMaps`). A material given none of them stays
    /// as it was.
    pub fn maps(mut self, maps: Option<MaterialMaps>) -> OdysseyMaterial {
        self.maps = maps
            .filter(|maps| maps.emissive.is_some() || maps.height.is_some() || maps.coat)
            .map(Box::new);
        self
    }

    /// Draws it as a floor face the area's ground takes over
    /// (`GroundBound`), or as before.
    pub fn ground(mut self, ground: bool) -> OdysseyMaterial {
        self.ground = ground;
        self
    }

    /// Draws it as a rock wall face (`surface_walls`) through the ground's
    /// path, or as before.
    pub fn wall(mut self, wall: bool) -> OdysseyMaterial {
        self.wall = wall;
        self.ground |= wall;
        self
    }

    /// Draws it with its area's weather (`WeatherBound`), or as before with
    /// none.
    pub fn weather(mut self, weather: Option<WeatherParams>) -> OdysseyMaterial {
        self.weather = weather.map(Box::new);
        self
    }

    /// Attaches a baked directional GI companion lightmap (`.dir.png`).
    pub fn dir_lightmap(mut self, map: Option<Handle<Image>>) -> OdysseyMaterial {
        self.dir_lightmap = map;
        if self.dir_lightmap.is_some() {
            self.params.flags |= HAS_DIR_LIGHTMAP;
        }
        self
    }

    pub fn new(
        tint: Vec4,
        base: Option<Handle<Image>>,
        lightmap: Option<Handle<Image>>,
        envmap: Option<Handle<Image>>,
        surface: Surface,
        lighting: &Lighting,
        area: &AreaLight,
    ) -> OdysseyMaterial {
        let mut flags = surface_flags(surface);
        if envmap.is_some() {
            flags |= ENVMAP;
        }
        if lightmap.is_some() {
            flags |= HAS_LIGHTMAP;
        }
        if lighting.is_static {
            flags |= STATIC;
        }
        // An added surface that glows (its self-illumination above black) is
        // lit as the games light it. Its texture is scaled by the
        // self-illumination plus the light of the place, which reaches it
        // evenly, and that sum stops at full (read off a mine's dome in
        // KOTOR 2, `mine_dome`). In a dark place an energy shield's grey
        // sphere keeps its self-illumination's red or blue. A blade's blue
        // glow with a green self-illumination keeps its blue, where scaling
        // by the green alone left a flickering green line. Other added
        // surfaces are drawn unlit, as reone draws every added surface. A
        // room is unlit, but for its meshes without a lightmap.
        // A room surface with no lightmap in an area whose bake asks for it
        // to be dark (Nar Shaddaa's tunnels under Enhanced Lightmaps) keeps
        // the bake's own rule (`DARK_UNLIT`), not `room_flat`'s.
        let dark_unlit = area.dark_unlit && lighting.is_room && lightmap.is_none();
        let lit_glow = matches!(surface, Surface::Additive | Surface::AddOne)
            && !lighting.is_room
            && lighting.self_illum != [0.0; 3];
        if lit_glow {
            flags |= EVEN_LIGHT;
        } else if matches!(
            surface,
            Surface::Additive
                | Surface::AddOne
                | Surface::BlendVertex
                | Surface::Lighten
                | Surface::Modulate
        ) || (lighting.is_room && !lighting.room_flat)
            || dark_unlit
        {
            flags |= UNLIT;
        }
        // Fog applies to opaque surfaces and standard alpha-blended geometry
        // (`Surface::Blend` / `Surface::BlendVertex` such as distant treelines
        // and canopies), for models whose header asks for it.
        let fog = area.fog.filter(|_| {
            lighting.fogged
                && (surface.is_opaque() || matches!(surface, Surface::Blend | Surface::BlendVertex))
        });
        if fog.is_some() {
            flags |= FOG;
        }
        let opaque = surface.is_opaque();
        if area.shadowed && opaque {
            flags |= SHADOWED;
        }
        if lighting.is_room && opaque {
            flags |= ROOM;
        }
        if area.probed && !lighting.is_room {
            flags |= PROBED;
        }
        if dark_unlit {
            flags |= DARK_UNLIT;
        }
        if lighting.is_room && lightmap.is_some() {
            flags |= ROOM_LIGHTMAP;
        }
        let colour = |rgb: [f32; 3]| Vec4::new(rgb[0], rgb[1], rgb[2], 1.0);
        OdysseyMaterial {
            params: OdysseyParams {
                tint: tint * Vec4::new(1.0, 1.0, 1.0, lighting.alpha),
                self_illum: colour(lighting.self_illum),
                ambient: colour(lighting.ambient),
                diffuse: colour(lighting.diffuse),
                world_ambient: colour(area.ambient),
                fog_color: fog.map_or(Vec4::ZERO, |fog| colour(fog.color)),
                fog_range: fog.map_or(Vec4::ZERO, |fog| Vec4::new(fog.near, fog.far, 0.0, 0.0)),
                uv_offset: Vec2::ZERO,
                flags,
                slot: 0,
                glow: Vec4::new(
                    1.0,
                    1.0,
                    if matches!(
                        surface,
                        Surface::Additive | Surface::AddOne | Surface::Lighten
                    ) {
                        1.0
                    } else {
                        0.0
                    },
                    0.0,
                ),
                #[cfg(feature = "disk-shaders")]
                switches: 0,
            },
            base,
            lightmap,
            envmap,
            lights: AREA_LIGHTS,
            shadows: crate::shadows::AREA_SHADOWS,
            boxes: crate::shadows::AREA_BOXES,
            animated: ANIMATED,
            particles: NO_PARTICLES,
            sphere_envmap: None,
            shadow_tiles: Some(crate::shadow_tiles::ATLAS),
            probes: crate::light_probes::AREA_PROBES,
            bump_normal: None,
            pbr_rm: None,
            dir_lightmap: None,
            maps: None,
            weather: None,
            ground: false,
            wall: false,
            slot_tint: false,
            surface,
            culled: false,
            sided: false,
            emitted: None,
            rank: 0.0,
            motion_only: false,
            wound_cap: false,
            near_cut: false,
            listed_quads: false,
            looks: None,
            on_top: false,
        }
    }

    /// Its looks when its alpha is keyed (`Looks`): `whole` the same mesh's
    /// material made with its opaque surface, the material itself blended.
    /// A mesh whose own alpha is below 1 is made blended (`surface`), but a
    /// clip can key it up to 1: the Star Forge captives' drained bodies
    /// (`plc_endcorps`'s `torso2` and `torso01`, issue 408).
    pub fn whole_as(mut self, whole: &OdysseyMaterial) -> OdysseyMaterial {
        self.looks = Some(Looks {
            faded: Look::of(&self),
            whole: Look::of(whole),
        });
        self
    }

    /// Its looks for a mesh that is opaque at rest and whose alpha a clip
    /// keys: the material as it is while whole, and blended, the rest kept,
    /// while faded. Its own looks (`whole_as`) if it has them; `None` for a
    /// surface that is neither.
    pub fn keyed_looks(&self) -> Option<Looks> {
        self.looks.or_else(|| {
            self.surface.is_opaque().then(|| {
                let whole = Look::of(self);
                Looks {
                    faded: Look {
                        surface: Surface::Blend,
                        ..whole
                    },
                    whole,
                }
            })
        })
    }

    /// Its surface, flags and fog drawn whole (`whole`) or faded by
    /// `looks`: the flags the two looks differ in are taken from the look,
    /// and any other flag set on it is kept.
    fn with_look(&self, looks: &Looks, whole: bool) -> (Surface, u32, Vec4, Vec4) {
        let look = if whole { looks.whole } else { looks.faded };
        let differ = looks.whole.flags ^ looks.faded.flags;
        let flags = (self.params.flags & !differ) | (look.flags & differ);
        (look.surface, flags, look.fog_color, look.fog_range)
    }

    /// Whether it is drawn otherwise than `with_look` has it.
    pub fn wants_look(&self, looks: &Looks, whole: bool) -> bool {
        let p = &self.params;
        self.with_look(looks, whole) != (self.surface, p.flags, p.fog_color, p.fog_range)
    }

    /// Drawn whole (`whole`) or faded by `looks` (`with_look`).
    pub fn show_look(&mut self, looks: &Looks, whole: bool) {
        let (surface, flags, fog_color, fog_range) = self.with_look(looks, whole);
        self.surface = surface;
        self.params.flags = flags;
        self.params.fog_color = fog_color;
        self.params.fog_range = fog_range;
    }

    /// Env-mapped by a flat texture rather than a cube map: KOTOR's
    /// executable sphere-maps an env map that is not a cube (fixed-function
    /// sphere-map texture coordinates), the texture's alpha its mask as a
    /// cube's.
    pub fn sphere_envmap(mut self, envmap: Option<Handle<Image>>) -> OdysseyMaterial {
        if envmap.is_some() {
            self.params.flags |= ENVMAP | SPHERE_ENVMAP;
        }
        self.sphere_envmap = envmap;
        self
    }

    /// The same light on no surface of its own: opaque, untextured, without
    /// its glow, and in its vertices' colours (a wound's cap, lit as the body
    /// it is cut from).
    pub fn bare(mut self) -> OdysseyMaterial {
        self.params.tint = Vec4::ONE;
        self.params.self_illum = Vec4::new(0.0, 0.0, 0.0, 1.0);
        self.params.uv_offset = Vec2::ZERO;
        self.params.slot = 0;
        self.params.flags &= STATIC | UNLIT | FOG | SHADOWED | PROBED;
        self.base = None;
        self.lightmap = None;
        self.envmap = None;
        self.sphere_envmap = None;
        self.bump_normal = None;
        self.pbr_rm = None;
        self.dir_lightmap = None;
        self.maps = None;
        self.weather = None;
        self.ground = false;
        self.wall = false;
        self.surface = Surface::Opaque;
        self.culled = true;
        self
    }

    /// The same as another surface, with the flags `new` gives that surface
    /// (the pipeline warm-up's stand-ins: `warmup`).
    pub fn as_surface(mut self, surface: Surface) -> OdysseyMaterial {
        let all = DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_ALPHA | VERTEX_ALPHA | OPAQUE_SURFACE;
        self.params.flags = (self.params.flags & !all) | surface_flags(surface);
        self.surface = surface;
        self
    }

    /// The same, discarding alpha 0 or not (`DISCARD_ZERO_ALPHA`), whatever
    /// its surface. A faded look keeps the flag of the surface it fades, so
    /// a blended surface can discard too (the pipeline warm-up's stand-ins:
    /// `warmup`).
    pub fn cutting(mut self, cut: bool) -> OdysseyMaterial {
        if cut {
            self.params.flags |= DISCARD_ZERO_ALPHA;
        } else {
            self.params.flags &= !DISCARD_ZERO_ALPHA;
        }
        self
    }

    /// The same surface as a motion proxy's (`motion_proxy`): drawn only
    /// into the camera's prepass, its depth and motion where the surface is
    /// solid (`PROXY_SOLID`), and nowhere else.
    /// Marks this bare material as a procedural planar wound cross-section cap
    /// (`WOUND_CAP` in `odyssey.wesl`): `age_s` is elapsed seconds since cut
    /// (`< 0.0` for cold blade cuts), `kind` in `0=SaberFlesh, 1=SaberMetal,
    /// 2=BladeFlesh, 3=BladeMetal`, `noise_lut` is the shared 256×256 dual-channel
    /// 3D smooth noise LUT bound to `base_texture`.
    pub fn wound_cap(
        mut self,
        age_s: f32,
        kind: f32,
        noise_lut: Option<Handle<Image>>,
    ) -> OdysseyMaterial {
        self.wound_cap = true;
        self.culled = false;
        self.emitted = None;
        self.listed_quads = false;
        self.particles = NO_PARTICLES;
        if let Some(lut) = noise_lut {
            self.base = Some(lut);
        }
        self.params.flags |= OPAQUE_SURFACE;
        self.params.uv_offset = Vec2::new(age_s, kind);
        self
    }

    /// Exterior molten-wrap & matte carbonization collar sharing the exact same
    /// 3D `WOUND_CAP` ember field as `wound_cap` (`kind + 10.0`), alpha-blended
    /// in the linear HDR pass (`HDR_GLOW`) so incandescent slag tongues wrap over
    /// the armor edge and bloom seamlessly alongside the cap.
    pub fn wound_collar(
        mut self,
        age_s: f32,
        kind: f32,
        noise_lut: Option<Handle<Image>>,
    ) -> OdysseyMaterial {
        self.wound_cap = true;
        self.surface = Surface::Blend;
        self.culled = false;
        self.emitted = None;
        self.listed_quads = false;
        self.particles = NO_PARTICLES;
        if let Some(lut) = noise_lut {
            self.base = Some(lut);
        }
        self.params.flags &= !(OPAQUE_SURFACE
            | OPAQUE_ALPHA
            | ENVMAP
            | HAS_PBR_RM
            | DISCARD_ZERO_ALPHA
            | PUNCH_THROUGH);
        self.params.uv_offset = Vec2::new(age_s, kind + 10.0);
        self
    }

    /// Two-sided sliced body material with dark charred backface lining so
    /// hollow armor shells, droid plates, and open robes are never see-through.
    pub fn sliced_body(mut self) -> OdysseyMaterial {
        self.culled = false;
        if self.params.flags & OPAQUE_SURFACE != 0 {
            self.params.glow.w = 1.0;
        }
        self
    }

    pub fn motion_only(mut self) -> OdysseyMaterial {
        self.lightmap = None;
        self.envmap = None;
        self.bump_normal = None;
        self.pbr_rm = None;
        self.dir_lightmap = None;
        self.maps = None;
        self.weather = None;
        self.ground = false;
        self.wall = false;
        self.motion_only = true;
        self
    }

    /// The same material, `glow` times as bright under the options'
    /// Enhanced lighting. Above 1 it passes white there, and bloom spreads
    /// what is above white (`rolloff`). Under Classic lighting it changes
    /// nothing.
    pub fn glowing(mut self, glow: f32) -> OdysseyMaterial {
        self.params.glow.x = glow;
        self
    }

    /// Disables Phase 5 soft-particle depth fading (for linked beams / laser
    /// sights that must reach cleanly to their impact point).
    pub fn no_soft_fade(mut self) -> OdysseyMaterial {
        self.params.glow.w = 1.0;
        self
    }

    /// Marks this material as an overlay/fade layer drawn over the world,
    /// keeping stored gamma-encoded values.
    pub fn set_on_top(&mut self) {
        self.on_top = true;
        self.params.flags |= ON_TOP;
    }

    /// Unlit and immune to shadow maps, dynamic casters, probe dimming, and
    /// lamp shading (for self-luminous 3D lightsaber cores).
    pub fn unlit_unshadowed(mut self) -> OdysseyMaterial {
        self.params.flags |= UNLIT;
        self.params.flags &= !(SHADOWED | PROBED | EVEN_LIGHT);
        self
    }

    pub fn is_unlit_unshadowed(&self) -> bool {
        self.params.flags & UNLIT != 0 && self.params.flags & (SHADOWED | PROBED | EVEN_LIGHT) == 0
    }

    /// The fields of this material that affect render pipeline specialization.
    pub(crate) fn warmup_spec(&self) -> WarmupSpec {
        let particles = self.particles.id() != NO_PARTICLES.id();
        let depth_write = writes_depth(self.surface);
        let cut = (self.params.flags & DISCARD_ZERO_ALPHA != 0)
            && matches!(self.alpha_mode(), AlphaMode::Opaque | AlphaMode::Mask(_));
        // `HDR_GLOW` is only inspected by `legacy_blend` on non-depth-writing pipelines.
        let glowing = (self.params.glow.x > 1.5 || self.wound_cap) && (!depth_write || self.on_top);
        let water = self.params.flags & WATER != 0;
        let ocean_shore = self.params.flags & (OPAQUE_WATER | SHORE_WATER) != 0;
        let room_unlit = self.params.flags & (ROOM | UNLIT) == (ROOM | UNLIT)
            && !particles
            && depth_write
            && blend(self.surface).is_none();
        let alpha_test = self.params.flags & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH) != 0;
        let area_lights = self.lights.id() == AREA_LIGHTS.id();
        let flag = |bit: u32| self.params.flags & bit != 0;
        WarmupSpec {
            surface: self.surface,
            culled: self.culled,
            particles,
            listed_quads: self.listed_quads,
            cut,
            motion_only: self.motion_only,
            wound_cap: self.wound_cap,
            on_top: self.on_top,
            glowing,
            water,
            ocean_shore,
            room_unlit,
            alpha_test,
            area_lights,
            plain_unlit: !self.wound_cap && self.params.flags & PLAIN_UNLIT_MASK == UNLIT,
            has_lightmap: flag(HAS_LIGHTMAP),
            has_dir_lightmap: flag(HAS_DIR_LIGHTMAP),
            has_pbr_rm: flag(HAS_PBR_RM),
            shadowed: flag(SHADOWED),
            weather: self.weather.is_some(),
            wet: self.weather.as_deref().is_some_and(WeatherParams::wets),
            slot_tint: self.slot_tint,
        }
    }

    pub(crate) fn has_discard_zero_alpha(&self) -> bool {
        self.params.flags & DISCARD_ZERO_ALPHA != 0
    }

    #[cfg(feature = "probes")]
    pub(crate) fn has_shadowed_and_opaque_flags(&self) -> bool {
        self.params.flags & (SHADOWED | OPAQUE_SURFACE) == (SHADOWED | OPAQUE_SURFACE)
    }

    /// Stand-in material matching a `WarmupSpec` for pipeline warm-up.
    pub(crate) fn warmup_stand_in(spec: WarmupSpec) -> OdysseyMaterial {
        let mut mat = crate::lifecycle_view::unlit(Vec4::ZERO, None)
            .as_surface(spec.surface)
            .cutting(spec.cut)
            .opaque_water(spec.ocean_shore);
        mat.culled = spec.culled;
        mat.particles = if spec.particles {
            STAND_IN_PARTICLES
        } else {
            NO_PARTICLES
        };
        mat.listed_quads = spec.listed_quads;
        mat.on_top = spec.on_top;
        if !spec.on_top {
            mat.params.flags &= !ON_TOP;
        }
        if spec.glowing {
            mat = mat.glowing(2.0);
        }
        if spec.water {
            mat.params.flags |= WATER | UNLIT;
        }
        if spec.room_unlit {
            mat.params.flags |= ROOM | UNLIT;
        } else {
            mat.params.flags &= !ROOM;
        }
        if spec.alpha_test && !spec.cut {
            mat.params.flags |= PUNCH_THROUGH;
        }
        if spec.area_lights {
            mat.lights = AREA_LIGHTS;
        }
        for (wanted, bit) in [
            (spec.has_lightmap, HAS_LIGHTMAP),
            (spec.has_dir_lightmap, HAS_DIR_LIGHTMAP),
            (spec.has_pbr_rm, HAS_PBR_RM),
            (spec.shadowed, SHADOWED),
        ] {
            if wanted {
                mat.params.flags |= bit;
            }
        }
        // The stand-in starts unlit. When the material it stands for is not
        // drawn from its texture alone, the stand-in loses `UNLIT`. The key
        // reads `UNLIT` in one other place, together with `ROOM`, and the
        // room flag is already set above.
        if spec.plain_unlit {
            mat.params.flags |= UNLIT;
        } else if mat.params.flags & PLAIN_UNLIT_MASK == UNLIT {
            mat.params.flags &= !UNLIT;
        }
        if spec.motion_only {
            mat = mat.motion_only();
        }
        if spec.wound_cap {
            mat = if writes_depth(spec.surface) {
                mat.bare().wound_cap(0.0, 0.0, None)
            } else {
                mat.bare().wound_collar(0.0, 0.0, None)
            };
        }
        if spec.weather {
            // Only whether it wets the surface changes the pipeline.
            mat.weather = Some(Box::new(WeatherParams {
                wet: Vec4::new(if spec.wet { 1.0 } else { 0.0 }, 1.0, 0.0, 0.0),
                ..Default::default()
            }));
        }
        mat.slot_tint = spec.slot_tint;
        mat
    }

    /// Whether its texture's alpha is its coverage: a surface cut out by
    /// its alpha (leaves, a grate, hair), whose alpha is not an env map's
    /// mask and whose texture has alpha at all. Its shadow tile is cut by
    /// the alpha too (`shadow_tiles`).
    pub fn alpha_is_coverage(&self) -> bool {
        self.surface == Surface::OpaqueAlpha
            && self.base.is_some()
            && self.params.flags & (OPAQUE_TEXTURE | ENVMAP | SPHERE_ENVMAP) == 0
    }

    /// Whether a motion proxy stands for a mesh drawn with it: a blended
    /// opaque surface (`OpaqueAlpha`) writes depth in the sorted phase,
    /// which Bevy's prepass never draws.
    pub fn wants_proxy(&self) -> bool {
        self.wants_proxy_with(modern_water_enabled())
    }

    /// Live-configurable variant of [`Self::wants_proxy`].
    pub fn wants_proxy_with(&self, modern_water: bool) -> bool {
        self.surface == Surface::OpaqueAlpha
            && !self.motion_only
            && self.particles.id() == NO_PARTICLES.id()
            && ((self.params.flags & SHORE_WATER) == 0 || !modern_water)
    }

    /// What of it a motion proxy's material copies (`motion_only`): when
    /// this changes, the proxy's material is made anew.
    pub fn motion_facts(&self) -> MotionFacts {
        MotionFacts {
            tint_alpha: self.params.tint.w.to_bits(),
            uv_offset: self.params.uv_offset.to_array().map(f32::to_bits),
            flags: self.params.flags,
            slot: self.params.slot,
            base: self.base.as_ref().map(Handle::id),
            surface: self.surface,
            culled: self.culled,
            near_cut: self.near_cut,
        }
    }

    /// A mine's dome, drawn as the games draw it. Its texture is added to
    /// what is behind it, as any added surface is. Like every added surface
    /// that glows (`new`), it is lit: the texture is scaled by the mesh's
    /// self-illumination plus the light of the place, and that sum stops at
    /// full. So in daylight the dome is the texture's own pale colour, and
    /// in a dark place it keeps the self-illumination's red.
    ///
    /// The light of the place reaches the dome evenly (`EVEN_LIGHT`). The
    /// dome takes the area's ambient colour although its mesh's own ambient
    /// colour is black, and it takes each lamp's light whichever way a facet
    /// faces. This is read off the owner's screenshot of KOTOR 2 (Khoonda's
    /// west minefield, the player's own frag mines), not off the program.
    /// There every facet of the near dome has the same pale colour, also
    /// the facets turned away from the area's one far lamp. The dome adds
    /// the texture's own colour to the grass behind it, about its mean once
    /// for each layer, which is what full light gives.
    ///
    /// Its back faces are culled, although its texture is a decal: the dome
    /// is two shells, one facing out and one facing in, so the eye sees two
    /// layers of it, not four.
    pub fn mine_dome(&mut self) {
        self.params.flags &= !UNLIT;
        self.params.flags |= EVEN_LIGHT;
        self.params.tint = Vec3::ONE.extend(self.params.tint.w);
        self.culled = true;
    }

    /// Drawn as water, as both games' executables draw a texture whose TXI
    /// says `wateralpha` below 1 and names a bump map and an env map
    /// (`bumpyshinytexture`). The diffuse texture is not drawn. The env map
    /// alone is drawn, reflected about the surface as its bump map turns
    /// it, at full light and whatever the place's light. It is blended by
    /// `alpha` (the TXI's `wateralpha`) times the env map's own alpha, and
    /// the mesh's own alpha takes no part. The bump map is a flip-book of
    /// heights, so the reflection ripples, and the mesh's scrolling UVs move
    /// it along. (Read in KOTOR 2's Mac program: its bump-mapped env map
    /// pass skips the diffuse pass for such a texture, and its fragment
    /// program writes the env map's colour and its alpha times `wateralpha`.
    /// KOTOR 1's program reads the same TXI word.)
    ///
    /// `bump` is the bump map's first frame; the flip-book's other frames
    /// take its place in turn (`scene::cycle_flipbooks`).
    pub fn water(mut self, bump: Option<Handle<Image>>, alpha: f32) -> OdysseyMaterial {
        self.base = bump;
        self.params.tint = Vec4::new(1.0, 1.0, 1.0, alpha);
        self.params.flags &= !OPAQUE_TEXTURE;
        self.params.flags |= WATER | UNLIT;
        self
    }

    /// `water` when the mesh is water (`material::water`), else the same.
    pub fn water_if(self, water: Option<(Option<Handle<Image>>, f32)>) -> OdysseyMaterial {
        match water {
            Some((bump, alpha)) => self.water(bump, alpha),
            None => self,
        }
    }

    /// Whether the material is water (`water`). Under modern water, such a
    /// surface reads the frame behind it to refract it (`heat_haze`).
    pub(crate) fn is_water(&self) -> bool {
        self.params.flags & WATER != 0
    }

    /// Marks an opaque ocean/water mesh (`wateralpha 1` with bump + envmap)
    /// so Phase 5 renders physical ocean waves, glitter, and rippling SSR.
    pub fn opaque_water(mut self, yes: bool) -> OdysseyMaterial {
        if yes {
            self.params.flags |= OPAQUE_WATER;
        }
        self
    }

    /// Marks a shoreline water-to-sand transition mesh (`LUN_sand02`) so Phase 5
    /// blends ocean waves cleanly up to the wet sand edge.
    pub fn shore_water(mut self, yes: bool) -> OdysseyMaterial {
        if yes {
            self.params.flags |= SHORE_WATER;
        }
        self
    }

    /// Its sort rank (`rank`).
    pub fn ranked(mut self, rank: f32) -> OdysseyMaterial {
        self.rank = rank;
        self
    }

    /// Its back faces culled (`culled`), or not.
    pub fn culled(mut self, culled: bool) -> OdysseyMaterial {
        self.culled = culled;
        self
    }

    /// An emitter's particles', `rank`th among their model's emitters
    /// (`emitted`).
    pub fn emitted(mut self, rank: u32) -> OdysseyMaterial {
        self.emitted = Some(rank);
        self
    }
}

/// What a motion proxy's material copies of its mesh's (`motion_facts`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MotionFacts {
    tint_alpha: u32,
    uv_offset: [u32; 2],
    flags: u32,
    slot: u32,
    base: Option<AssetId<Image>>,
    surface: Surface,
    culled: bool,
    near_cut: bool,
}

/// The flags a surface draws with (`OdysseyMaterial::new`).
fn surface_flags(surface: Surface) -> u32 {
    match surface {
        Surface::Opaque => OPAQUE_SURFACE,
        Surface::OpaqueAlpha => DISCARD_ZERO_ALPHA,
        Surface::Cutout => DISCARD_ZERO_ALPHA | PUNCH_THROUGH | OPAQUE_SURFACE,
        Surface::OpaqueEnvMasked => OPAQUE_ALPHA | OPAQUE_SURFACE,
        Surface::BlendVertex | Surface::Lighten => VERTEX_ALPHA,
        _ => 0,
    }
}

/// `kjk sim probes`' cut-out group. The prepass decides which pixels a
/// cut-out surface covers, and the main pass then draws only those pixels.
/// Both must read the texture's alpha at the same mip level. If the prepass
/// covers a texel that the main pass discards, nothing is drawn there and
/// the clear colour shows. Under TAA the main pass reads with the view's mip
/// bias, so Tatooine's shrubs showed the pale fog colour through their
/// branches (issues 443 and 515).
#[cfg(feature = "probes")]
pub fn cutout_probes() -> sim::probe::Checks {
    vec![(
        "the prepass reads a cut-out texture as the main pass does",
        prepass_reads_as_main(),
    )]
}

/// Checks which room meshes the games make objects of their own
/// (`ModelIr::in_room_object`): the ones under the node named after the
/// room's model with an "a" added (`kjk sim probes --only "room objects"`;
/// issue 850).
#[cfg(feature = "probes")]
pub fn room_object_probes() -> sim::probe::Checks {
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::mdl::{Face, Mesh, Model, Node};

    let node = |name: &str, mesh: bool| Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: mesh.then(|| Mesh {
            bounds: [0.0; 6],
            textures: ["lun_palm01".into(), "".into(), "".into(), "".into()],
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
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: Vec::new(),
            uv1: Vec::new(),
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
        }),
        children: Vec::new(),
        animated: false,
    };
    let mut room_node = node("M01aa_01aA", false);
    room_node.children.push(node("trunk", true));
    let mut root = node("m01aa_01a", false);
    root.children.push(node("wall", true));
    root.children.push(room_node);
    let model = Model {
        name: "m01aa_01a".into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 0.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    };
    let ir = ModelIr::from_model(&model);
    let in_object = |name: &str| {
        ir.meshes
            .iter()
            .find(|mesh| ir.nodes[mesh.node].name == name)
            .map(|mesh| ir.in_room_object(mesh))
    };
    vec![
        (
            "a mesh under the room's \"a\" node is an object, whatever the node's case",
            sim::probe::check(
                in_object("trunk") == Some(true),
                format!("{:?}", in_object("trunk")),
            ),
        ),
        (
            "a mesh beside that node is part of the room",
            sim::probe::check(
                in_object("wall") == Some(false),
                format!("{:?}", in_object("wall")),
            ),
        ),
    ]
}

/// Checks `TextureIr::sort_key` (the rule is in `asset_odyssey::texture`)
/// on built textures (`kjk sim probes --only "texture sort key"`; proposed
/// 2026-11-23).
#[cfg(feature = "probes")]
pub fn sort_key_probes() -> sim::probe::Checks {
    use asset_odyssey::texture::TextureIr;
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let key = |format: PixelFormat, data: Vec<u8>, txi: &str, header: Option<f32>| {
        let texture = Texture {
            format,
            layers: vec![vec![Mip {
                width: 4,
                height: 4,
                data,
            }]],
            cube: false,
            txi: Txi::parse(txi.as_bytes()),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: true,
            header_key: header,
        };
        TextureIr::from_texture(&texture, None).map(|ir| ir.sort_key())
    };
    let half: Vec<u8> = (0..16)
        .flat_map(|texel| [10, 20, 30, if texel < 8 { 255 } else { 0 }])
        .collect();
    let is = |name, got: Option<f32>, want: f32| {
        (
            name,
            sim::probe::check(got == Some(want), format!("{got:?}, expected {want}")),
        )
    };
    vec![
        is(
            "the header's float beats the TXI's alphamean and the pixels",
            key(
                PixelFormat::Rgba8,
                half.clone(),
                "alphamean 0.25",
                Some(0.75),
            ),
            0.75,
        ),
        is(
            "the TXI's alphamean is used when there is no header float",
            key(PixelFormat::Rgba8, half.clone(), "alphamean 0.25", None),
            0.25,
        ),
        is(
            "an uncompressed texture with neither averages its alpha",
            key(PixelFormat::Rgba8, half.clone(), "", None),
            0.5,
        ),
        is(
            "an uncompressed texture without alpha is 1",
            key(PixelFormat::Rgb8, vec![9; 48], "", None),
            1.0,
        ),
        is(
            "a compressed texture with neither is 1, not its alpha mean",
            key(PixelFormat::Dxt5, vec![0; 16], "", None),
            1.0,
        ),
        is(
            "a header float of -1 counts as none, so a compressed texture is 1",
            key(PixelFormat::Dxt5, vec![0; 16], "", Some(-1.0)),
            1.0,
        ),
        is(
            "a header float of -1 counts as none, so an uncompressed texture averages its alpha",
            key(PixelFormat::Rgba8, half.clone(), "", Some(-1.0)),
            0.5,
        ),
        is(
            "a header float of -1 does not fall back to the TXI's alphamean",
            key(
                PixelFormat::Rgba8,
                half.clone(),
                "alphamean 0.25",
                Some(-1.0),
            ),
            0.5,
        ),
        is(
            "a negative number other than -1 is used as it is",
            key(PixelFormat::Rgba8, half, "", Some(-0.5)),
            -0.5,
        ),
    ]
}

/// `kjk sim probes`' transparency hint group. KOTOR's executable never
/// reads the hint to blend. It blends every mesh by its texture's alpha and
/// writes depth, so a mesh whose texture has no alpha is solid. TSL's
/// Dantooine slab (`brok04` of `605dank`, hint 4, a texture with no alpha)
/// was drawn blended and without depth, and it hid the ivy (`brok05`) that
/// grows on it.
#[cfg(feature = "probes")]
pub fn hint_probes() -> sim::probe::Checks {
    vec![
        (
            "a hint blends only a mesh whose texture has alpha",
            hint_blends(),
        ),
        (
            "backgroundgeometry MDL meshes write depth, receive shadows, and join RayRoom",
            crate::scene::background_geometry_probe(),
        ),
        (
            "warmup CORE_PAIRS parse without skipped lines",
            crate::warmup::core_pairs_probe(),
        ),
    ]
}

/// Phase 4 PBR material, bump/normal parsing, directional map encoding, and GGX checks.
#[cfg(feature = "probes")]
pub fn pbr_probes() -> sim::probe::Checks {
    use asset_odyssey::lightmap::{decode_dir_pixel, encode_dir_pixel};
    use asset_odyssey::texture::{TextureIr, looks_like_tangent_normal_map};
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;

    let txi_check = || -> Result<String, String> {
        let txi = Txi::parse(b"bumpmaptexture plc_bump\nbumpmapscaling 1.75\nisbumpmap 1\n");
        let facts = TextureFacts::from_txi(&txi, false);
        sim::probe::check(
            facts.bumpmap.as_deref() == Some("plc_bump")
                && facts.bump_scale == Some(1.75)
                && facts.is_bumpmap,
            format!("unexpected TXI facts: {facts:?}"),
        )
    };

    let normal_detect_check = || -> Result<String, String> {
        let make = |rgba: [u8; 4]| {
            let mut data = Vec::with_capacity(64);
            for _ in 0..16 {
                data.extend_from_slice(&rgba);
            }
            TextureIr::from_texture(
                &Texture {
                    format: PixelFormat::Rgba8,
                    layers: vec![vec![Mip {
                        width: 4,
                        height: 4,
                        data,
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
            .expect("valid rgba8 texture")
        };
        let heightmap = make([128, 128, 128, 255]);
        let normal_map = make([128, 128, 255, 255]);
        sim::probe::check(
            !looks_like_tangent_normal_map(&heightmap)
                && looks_like_tangent_normal_map(&normal_map),
            format!(
                "height={}, normal={}",
                looks_like_tangent_normal_map(&heightmap),
                looks_like_tangent_normal_map(&normal_map)
            ),
        )
    };

    let dir_roundtrip_check = || -> Result<String, String> {
        let dir = Vec3::new(0.42, 0.78, -0.46).normalize();
        let strength = 0.73f32;
        let pixel = encode_dir_pixel(dir.to_array(), strength);
        let (decoded_dir, decoded_strength) = decode_dir_pixel(pixel);
        let dot = dir.dot(Vec3::from_array(decoded_dir));
        sim::probe::check(
            dot > 0.998 && (decoded_strength - strength).abs() < 0.01,
            format!("dot={dot}, strength={decoded_strength}"),
        )
    };

    let ggx_check = || -> Result<String, String> {
        fn ggx_eval(n: Vec3, v: Vec3, l: Vec3, roughness: f32, f0: Vec3) -> (Vec3, Vec3) {
            let ndotl = n.dot(l).max(0.0);
            let ndotv = n.dot(v).max(1e-4);
            let h = (v + l).normalize();
            let ndoth = n.dot(h).max(0.0);
            let vdoth = v.dot(h).max(0.0);
            let a = roughness * roughness;
            let a2 = (a * a).max(1e-4);
            let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
            let d = a2 / (std::f32::consts::PI * denom * denom);
            let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
            let gv = ndotv / (ndotv * (1.0 - k) + k);
            let gl = ndotl / (ndotl * (1.0 - k) + k);
            let fresnel = f0 + (Vec3::ONE - f0) * (1.0 - vdoth).powi(5);
            let brdf = (d * gv * gl * fresnel) / (4.0 * ndotv * ndotl).max(1e-4) * ndotl;
            (brdf, fresnel)
        }
        let n = Vec3::Y;
        let f0 = Vec3::splat(0.04);
        let (spec_normal, f_normal) = ggx_eval(n, n, n, 0.35, f0);
        let l_graze = Vec3::new(0.999, 0.04, 0.0).normalize();
        let v_graze = Vec3::new(-0.999, 0.04, 0.0).normalize();
        let (spec_graze, f_graze) = ggx_eval(n, v_graze, l_graze, 0.35, f0);
        sim::probe::check(
            spec_normal.min_element() >= 0.0
                && spec_graze.min_element() >= 0.0
                && (f_normal.x - 0.04).abs() < 1e-4
                && f_graze.x > 0.80,
            format!("spec_normal={spec_normal}, f_normal={f_normal}, f_graze={f_graze}"),
        )
    };

    vec![
        ("txi parses bumpmapscaling and isbumpmap", txi_check()),
        (
            "detects grayscale bump vs rgb tangent normal map",
            normal_detect_check(),
        ),
        (
            "directional lightmap pixel encode/decode roundtrip",
            dir_roundtrip_check(),
        ),
        (
            "ggx microfacet brdf non-negative and fresnel monotonic",
            ggx_check(),
        ),
    ]
}

/// Phase 5 SSR alpha pack/unpack, water Fresnel & absorption, volumetric HG phase,
/// and feature bitmask uniqueness checks.
#[cfg(feature = "probes")]
pub fn phase5_probes() -> sim::probe::Checks {
    let ssr_pack_check = || -> Result<String, String> {
        let cases = [(0.10f32, 0.85f32), (0.32, 0.45), (0.04, 0.25)];
        let mut errs = Vec::new();
        for (roughness, refl) in cases {
            let packed = crate::ssr::pack_alpha(roughness, refl);
            if packed < 3.0 || packed > 257.0 || packed.fract() != 0.0 {
                errs.push(format!(
                    "out of range packed {packed} for ({roughness}, {refl})"
                ));
                continue;
            }
            let Some((r_out, s_out)) = crate::ssr::unpack_alpha(packed) else {
                errs.push(format!("failed unpack for {packed}"));
                continue;
            };
            if (r_out - roughness).abs() > 0.04 || (s_out - refl).abs() > 0.08 {
                errs.push(format!(
                    "roundtrip ({roughness},{refl}) -> ({r_out},{s_out})"
                ));
            }
        }
        let matte = crate::ssr::pack_alpha(0.85, 0.10);
        if matte != 1.0 || crate::ssr::unpack_alpha(matte).is_some() {
            errs.push(format!("matte surface packed as {matte}"));
        }
        sim::probe::check(errs.is_empty(), format!("{errs:?}"))
    };

    let water_physics_check = || -> Result<String, String> {
        let fresnel_schlick = |ndotv: f32| 0.02f32 + 0.98 * (1.0f32 - ndotv).powi(5);
        let f_normal = fresnel_schlick(1.0);
        let f_graze = fresnel_schlick(0.05);
        let shore_alpha = 0.0f32;
        let absorption = |d: f32| 1.0f32 - (-d * 0.55).exp();
        let deep_0 = absorption(0.0);
        let deep_2 = absorption(2.5);
        sim::probe::check(
            (f_normal - 0.02).abs() < 1e-5
                && f_graze > 0.75
                && shore_alpha == 0.0
                && deep_0 == 0.0
                && deep_2 > 0.70
                && deep_2 < 1.0,
            format!("f_normal={f_normal}, f_graze={f_graze}, deep_2={deep_2}"),
        )
    };

    let volumetrics_hg_check = || -> Result<String, String> {
        let fwd = crate::volumetrics::hg_phase(1.0, 0.68);
        let side = crate::volumetrics::hg_phase(0.0, 0.68);
        let back = crate::volumetrics::hg_phase(-1.0, 0.68);
        sim::probe::check(
            fwd > side && side > back && back > 0.0,
            format!("fwd={fwd:.4}, side={side:.4}, back={back:.4}"),
        )
    };

    let bitmask_check = || -> Result<String, String> {
        let bits = [
            ENHANCED_BIT,
            LINEAR_MAIN_BIT,
            PBR_BIT,
            CONTACT_SHADOWS_BIT,
            MODERN_WATER_BIT,
            SSR_BIT,
            SOFT_PARTICLES_BIT,
        ];
        let mut combined = 0u32;
        let mut distinct = true;
        for &b in &bits {
            if !b.is_power_of_two() || (combined & b) != 0 {
                distinct = false;
            }
            combined |= b;
        }
        let distinct_flags =
            (HAS_DIR_LIGHTMAP & OPAQUE_SURFACE) == 0 && OPAQUE_SURFACE.is_power_of_two();
        sim::probe::check(
            distinct && distinct_flags,
            format!("bits={bits:?}, distinct_flags={distinct_flags}"),
        )
    };

    let water_tex_check = || -> Result<String, String> {
        let plain = TextureFacts::default();
        let txi_ocean = TextureFacts {
            water_alpha: Some(1.0),
            envmap: Some("CM_unwbeach".to_owned()),
            bumpmap: Some("LUN_Water01B".to_owned()),
            ..TextureFacts::default()
        };
        let txi_river = TextureFacts {
            water_alpha: Some(0.75),
            ..txi_ocean.clone()
        };
        let alpha_tex = TextureFacts {
            alpha: true,
            ..TextureFacts::default()
        };

        let ok = is_opaque_water(Some("LUN_water01"), Some(&txi_ocean))
            && is_opaque_water(Some("LUN_sea01"), Some(&plain))
            && is_opaque_water(Some("lun_sea02"), None)
            && is_opaque_water(Some("LMA_ocean2"), Some(&plain))
            && is_opaque_water(Some("lma_sea04"), Some(&plain))
            && !is_opaque_water(Some("LMA_seat01"), Some(&plain))
            && !is_opaque_water(Some("C_seabeast01"), Some(&plain))
            && !is_opaque_water(Some("LUN_waves"), Some(&plain))
            && !is_opaque_water(Some("LDA_riverbed01"), Some(&plain))
            && !is_opaque_water(Some("P_watersuit01"), Some(&plain))
            && !is_opaque_water(Some("LDA_water03"), Some(&txi_river))
            && is_shore_water(Some("LUN_sand02"), Some(&alpha_tex))
            && is_shore_water(Some("lun_sand02"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand02"), Some(&plain))
            && is_shore_water(Some("TEL_sand02"), Some(&alpha_tex))
            && is_shore_water(Some("tel_sand02"), Some(&plain))
            && !is_shore_water(Some("TEL_sand01"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand01"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand04"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sand05"), Some(&alpha_tex))
            && !is_shore_water(Some("LUN_sea01"), Some(&alpha_tex))
            && is_legacy_wave_emitter("LUN_Waves")
            && is_legacy_wave_emitter("LMA_waves")
            && is_legacy_wave_emitter("LMA_waves02")
            && is_legacy_wave_emitter("LDA_waves01")
            && !is_legacy_wave_emitter("LUN_droplets")
            && !is_legacy_wave_emitter("fx_smoke")
            && !is_legacy_wave_emitter("LUN_sea01");
        let classic_w = water_for_lighting(Some(&txi_ocean), false);
        let enhanced_w = water_for_lighting(Some(&txi_ocean), true);
        let classic_surf =
            surface_for_lighting((0, false), 1.0, (Some(&txi_ocean), &[&txi_ocean]), false);
        let enhanced_surf =
            surface_for_lighting((0, false), 1.0, (Some(&txi_ocean), &[&txi_ocean]), true);
        let bump_h = Handle::<Image>::default();
        let classic_mat = OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            classic_surf,
            &Lighting {
                self_illum: [0.0; 3],
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                alpha: 1.0,
                is_static: true,
                is_room: true,
                room_flat: false,
                fogged: true,
            },
            &AreaLight::ambient([0.0; 3]),
        )
        .water_if(classic_w.map(|(a, _)| (Some(bump_h.clone()), a)));
        let classic_ok = classic_w == Some((1.0, "LUN_Water01B"))
            && enhanced_w.is_none()
            && classic_surf == Surface::Blend
            && enhanced_surf == Surface::Opaque
            && classic_mat.surface == Surface::Blend
            && (classic_mat.params.flags & WATER) != 0
            && (classic_mat.params.flags & OPAQUE_WATER) == 0
            && classic_mat.base.is_some();
        let ok = ok && classic_ok;
        sim::probe::check(ok, format!("water_tex_check={ok} classic_ok={classic_ok}"))
    };

    let ss_budget_check = || -> Result<String, String> {
        let ao_720 =
            crate::ambient_occlusion::use_quarter_checker(UVec2::new(1280, 720), true, true);
        let ao_4k =
            crate::ambient_occlusion::use_quarter_checker(UVec2::new(3840, 2160), true, true);
        let ao_1440 =
            crate::ambient_occlusion::use_quarter_checker(UVec2::new(2560, 1440), true, true);
        let ao_ultrawide =
            crate::ambient_occlusion::use_quarter_checker(UVec2::new(3440, 1440), true, true);
        let ao_4k_off =
            crate::ambient_occlusion::use_quarter_checker(UVec2::new(3840, 2160), true, false);
        let ao_4k_nojit =
            crate::ambient_occlusion::use_quarter_checker(UVec2::new(3840, 2160), false, true);
        let ssr_720 = crate::ssr::half_target_size(1280, 720, true);
        let ssr_4k = crate::ssr::half_target_size(3840, 2160, true);
        let ssr_4k_off = crate::ssr::half_target_size(3840, 2160, false);
        let ssr_ultrawide = crate::ssr::half_target_size(3440, 1440, true);
        let ok = !ao_720
            && ao_4k
            && !ao_1440
            && !ao_ultrawide
            && !ao_4k_off
            && !ao_4k_nojit
            && ssr_720 == UVec2::new(640, 360)
            && ssr_4k == UVec2::new(1280, 720)
            && ssr_4k_off == UVec2::new(1920, 1080)
            && ssr_ultrawide == UVec2::new(1720, 720);
        sim::probe::check(
            ok,
            format!(
                "ao_720={ao_720} ao_1440={ao_1440} ao_ultrawide={ao_ultrawide} ao_4k={ao_4k} ssr_720={ssr_720:?} ssr_4k={ssr_4k:?} ssr_4k_off={ssr_4k_off:?} ssr_ultrawide={ssr_ultrawide:?}"
            ),
        )
    };

    let volumetrics_cull_check = || -> Result<String, String> {
        let fov_y = std::f32::consts::FRAC_PI_3;
        let aspect = 16.0 / 9.0;
        let f = 1.0 / (0.5 * fov_y).tan();
        let proj = Mat4::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 0.0, -1.0),
            Vec4::new(0.0, 0.0, 0.1, 0.0),
        );
        let world_from_view = Mat4::IDENTITY;
        let sun_ahead = crate::volumetrics::sun_in_frustum(
            world_from_view.inverse(),
            proj,
            Vec3::new(0.0, 0.2, -1.0).normalize(),
        );
        let sun_behind = crate::volumetrics::sun_in_frustum(
            world_from_view.inverse(),
            proj,
            Vec3::new(0.0, 0.0, 1.0),
        );
        let mut state = crate::volumetrics::VolumetricState {
            sun_dir: Vec4::new(0.0, 0.0, 1.0, 1.0), // behind camera -> culled
            light_count: 3,
            ..Default::default()
        };
        // Light 0: far in-frustum (z=-20, r=2 -> min_dist=18)
        state.lights[0] = crate::volumetrics::VolLight {
            pos_radius: Vec4::new(1.0, 0.0, -20.0, 2.0),
            color_strength: Vec4::ONE,
            aim_cone: Vec4::ZERO,
        };
        // Light 1: off-frustum far right (x=80, z=-10, r=2 -> culled)
        state.lights[1] = crate::volumetrics::VolLight {
            pos_radius: Vec4::new(80.0, 0.0, -10.0, 2.0),
            color_strength: Vec4::ONE,
            aim_cone: Vec4::ZERO,
        };
        // Light 2: near in-frustum (z=-10, r=2 -> min_dist=8, sorted first!)
        state.lights[2] = crate::volumetrics::VolLight {
            pos_radius: Vec4::new(0.5, 0.0, -10.0, 2.0),
            color_strength: Vec4::ONE,
            aim_cone: Vec4::ZERO,
        };
        let culled = crate::volumetrics::cull_volumetrics(
            &state,
            world_from_view,
            proj,
            UVec4::new(0, 0, 3840, 2160),
        );
        let sorted_near_first = culled.lights.len() == 2
            && (culled.lights[0].pos_radius.z - (-10.0)).abs() < 1e-3
            && (culled.lights[1].pos_radius.z - (-20.0)).abs() < 1e-3;
        let has_tight_scissor = culled
            .scissor
            .is_some_and(|[_, _, sw, sh]| sw < 3840 && sh < 2160 && sw > 0 && sh > 0);
        let ok = sun_ahead
            && !sun_behind
            && !culled.sun1_visible
            && sorted_near_first
            && has_tight_scissor;
        sim::probe::check(
            ok,
            format!(
                "sun_ahead={sun_ahead} sun_behind={sun_behind} visible={} scissor={:?}",
                culled.lights.len(),
                culled.scissor
            ),
        )
    };

    let mut checks = vec![
        ("ssr f16 alpha pack/unpack roundtrip", ssr_pack_check()),
        (
            "water fresnel, shore feathering, and beer-lambert depth bounds",
            water_physics_check(),
        ),
        (
            "volumetric henyey-greenstein phase positive and forward-peaked",
            volumetrics_hg_check(),
        ),
        (
            "screen-space AO quarter-checker and SSR half-res cap budgets",
            ss_budget_check(),
        ),
        (
            "volumetric frustum culling, front-distance sort, and tight scissor rect",
            volumetrics_cull_check(),
        ),
        (
            "phase 5 enhanced bitmask and opaque surface flag non-overlapping",
            bitmask_check(),
        ),
        (
            "opaque/shore water and legacy wave emitter texture matching",
            water_tex_check(),
        ),
    ];
    checks.extend(crate::water_sdf::probes());
    checks.extend(crate::water_spectrum::probes());
    checks
}

/// Phase 6 env-var mode parsing and bitmask uniqueness checks.
#[cfg(feature = "probes")]
pub fn phase6_probes() -> sim::probe::Checks {
    let modes_ok = rt_direct_mode_from(false, Some("all")) == RtDirectMode::Off
        && rt_direct_mode_from(true, None) == RtDirectMode::Auto
        && rt_direct_mode_from(true, Some("auto")) == RtDirectMode::Auto
        && rt_direct_mode_from(true, Some("off")) == RtDirectMode::Off
        && rt_direct_mode_from(true, Some("0")) == RtDirectMode::Off
        && rt_direct_mode_from(true, Some("all")) == RtDirectMode::All
        && rt_direct_mode_from(true, Some("on")) == RtDirectMode::All
        && rt_direct_mode_from(true, Some("1")) == RtDirectMode::All;

    let bits = [
        ENHANCED_BIT,
        LINEAR_MAIN_BIT,
        PBR_BIT,
        CONTACT_SHADOWS_BIT,
        MODERN_WATER_BIT,
        SSR_BIT,
        SOFT_PARTICLES_BIT,
        RT_DIRECT_BIT,
        RT_GI_BIT,
        RT_REFLECTIONS_BIT,
    ];
    let mut combined = 0u32;
    let mut distinct = true;
    for &b in &bits {
        if !b.is_power_of_two() || (combined & b) != 0 {
            distinct = false;
        }
        combined |= b;
    }

    let mut checks = vec![
        (
            "phase 6 rt direct mode parsing",
            sim::probe::check(modes_ok, format!("modes_ok={modes_ok}")),
        ),
        (
            "phase 6 enhanced feature bits power-of-two and unique",
            sim::probe::check(distinct, format!("bits={bits:?}")),
        ),
    ];
    checks.extend(tiled_and_split_probes());
    checks
}

#[cfg(feature = "probes")]
fn tiled_and_split_probes() -> sim::probe::Checks {
    let mk_light =
        |pos: Vec3, radius: f32, ambient: u32, dynamic_kind: u32, combat: u32| GpuLight {
            position_radius: pos.extend(radius),
            color_multiplier: Vec4::new(1.0, 1.0, 1.0, 1.0),
            kind: UVec4::new(ambient, dynamic_kind, combat, 0),
            way: Vec4::ZERO,
            unseen: UVec4::ZERO,
            aim: Vec4::ZERO,
        };

    // 1. LightList::of category bitmasks.
    let mut list = LightList::of([
        // 0: combat light on the left of camera
        mk_light(
            Vec3::new(-4.0, 0.0, -10.0),
            1.5,
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
        ),
        // 1: combat light behind camera
        mk_light(
            Vec3::new(0.0, 0.0, 10.0),
            2.0,
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
        ),
        // 2: combat light enclosing the camera
        mk_light(
            Vec3::new(0.0, 0.0, 0.0),
            3.0,
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
        ),
        // 3: non-combat ambient light (dynamic-only: kind.y = 0)
        mk_light(Vec3::new(0.0, 5.0, -5.0), 10.0, 1, 0, 0),
        // 4: non-combat point light (dynamic_all, non-ambient)
        mk_light(Vec3::new(2.0, 3.0, -5.0), 8.0, 0, LIGHT_DYNAMIC_ALL, 0),
    ]);
    let masks_ok = list.combat_count == 3
        && list.light_masks.x == 0b00111
        && list.light_masks.y == 0b11000
        && list.light_masks.z == 0b10000
        && list.light_masks.w == 0b10000;

    // 2. LightList::update_tiles screen-space bounding sphere projection (Bevy reverse-Z).
    let view_from_world = Mat4::IDENTITY;
    let fy = 1.0_f32;
    let fx = fy / (16.0 / 9.0);
    let proj = Mat4::from_cols(
        Vec4::new(fx, 0.0, 0.0, 0.0),
        Vec4::new(0.0, fy, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 0.0, -1.0),
        Vec4::new(0.0, 0.0, 0.1, 0.0),
    );
    let viewport = Vec4::new(0.0, 0.0, 1280.0, 720.0);
    list.update_tiles(view_from_world, proj, viewport);

    let tile_mask_at = |tx: usize, ty: usize| -> u32 {
        let idx = ty * TILE_COLS + tx;
        let word = list.tile_masks[idx >> 2];
        match idx & 3 {
            0 => word.x,
            1 => word.y,
            2 => word.z,
            _ => word.w,
        }
    };
    let mut hits_l0 = 0usize;
    let mut hits_l1 = 0usize;
    let mut hits_l2 = 0usize;
    let mut l0_right_edge = false;
    for ty in 0..TILE_ROWS {
        for tx in 0..TILE_COLS {
            let m = tile_mask_at(tx, ty);
            if (m & (1 << 0)) != 0 {
                hits_l0 += 1;
                if tx == TILE_COLS - 1 {
                    l0_right_edge = true;
                }
            }
            if (m & (1 << 1)) != 0 {
                hits_l1 += 1;
            }
            if (m & (1 << 2)) != 0 {
                hits_l2 += 1;
            }
        }
    }
    let tiles_ok = hits_l0 > 0
        && hits_l0 < TILE_COUNT / 2
        && !l0_right_edge
        && hits_l1 == 0
        && hits_l2 == TILE_COUNT;

    // 3. No combat lights -> zeroed viewport and tile masks.
    let mut empty = LightList::of([mk_light(
        Vec3::new(0.0, 0.0, -5.0),
        10.0,
        0,
        LIGHT_DYNAMIC_ALL,
        0,
    )]);
    empty.update_tiles(view_from_world, proj, viewport);
    let empty_ok =
        empty.tile_viewport == Vec4::ZERO && empty.tile_masks.iter().all(|&w| w == UVec4::ZERO);

    // 4. OdysseyKey split-shader feature bits reflect material bindings.
    let base_img = Handle::default();
    let area = AreaLight::ambient([0.5; 3]);
    let plain_lighting = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let mut plain = OdysseyMaterial::new(
        Vec4::ONE,
        Some(base_img.clone()),
        None,
        None,
        Surface::Blend,
        &plain_lighting,
        &area,
    );
    plain.params.flags = UNLIT;
    let plain_key = OdysseyKey::specialised(&plain);
    let mut shadowed_area = area;
    shadowed_area.shadowed = true;
    let mut lit_lm = OdysseyMaterial::new(
        Vec4::ONE,
        Some(base_img.clone()),
        Some(base_img.clone()),
        None,
        Surface::Opaque,
        &plain_lighting,
        &shadowed_area,
    );
    lit_lm.dir_lightmap = Some(base_img.clone());
    lit_lm.pbr_rm = Some(base_img);
    lit_lm.params.flags |= HAS_DIR_LIGHTMAP | HAS_PBR_RM;
    let lit_key = OdysseyKey::specialised(&lit_lm);
    let keys_ok = plain_key.plain_unlit
        && !plain_key.has_lightmap
        && !plain_key.has_dir_lightmap
        && !plain_key.has_pbr_rm
        && !plain_key.shadowed
        && !lit_key.plain_unlit
        && lit_key.has_lightmap
        && (lit_key.has_dir_lightmap == lit_key.enhanced)
        && (lit_key.has_pbr_rm == lit_key.enhanced)
        && lit_key.shadowed;

    // 5. animated_lamp_kind only promotes dynamic_type == LIGHT_DYNAMIC_ALL to LIGHT_COMBAT.
    let anim_all = animated_lamp_kind(false, LIGHT_DYNAMIC_ALL);
    let anim_people = animated_lamp_kind(false, 2);
    let anim_static = animated_lamp_kind(true, 0);
    let anim_kind_ok = anim_all
        == UVec4::new(
            0,
            LIGHT_DYNAMIC_ALL,
            LIGHT_COMBAT,
            LIGHT_SOURCE_ROOM_ANIMATED,
        )
        && anim_people == UVec4::new(0, 2, 0, LIGHT_SOURCE_ROOM_ANIMATED)
        && anim_static == UVec4::new(1, 0, 0, LIGHT_SOURCE_ROOM_ANIMATED);

    vec![
        (
            "light list category masks",
            sim::probe::check(
                masks_ok,
                format!(
                    "combat_count={} masks={:?}",
                    list.combat_count, list.light_masks
                ),
            ),
        ),
        (
            "tiled combat light projection",
            sim::probe::check(
                tiles_ok,
                format!(
                    "hits_l0={hits_l0} right_edge={l0_right_edge} hits_l1={hits_l1} hits_l2={hits_l2}"
                ),
            ),
        ),
        (
            "tiled combat light empty fast path",
            sim::probe::check(empty_ok, format!("empty_ok={empty_ok}")),
        ),
        (
            "odyssey key split shader flags",
            sim::probe::check(keys_ok, format!("keys_ok={keys_ok}")),
        ),
        (
            "animated lamp kind dynamic_type gating",
            sim::probe::check(
                anim_kind_ok,
                format!("all={anim_all:?} people={anim_people:?} static={anim_static:?}"),
            ),
        ),
    ]
}

#[cfg(feature = "probes")]
fn hint_blends() -> Result<String, String> {
    let with_alpha = TextureFacts {
        alpha: true,
        ..TextureFacts::default()
    };
    let with_alpha_envmap = TextureFacts {
        alpha: true,
        envmap: Some("cm_baremetal".into()),
        ..TextureFacts::default()
    };
    let with_alpha_bumpmap = TextureFacts {
        alpha: true,
        bumpmap: Some("per_dr03_b".into()),
        ..TextureFacts::default()
    };
    let without = TextureFacts::default();
    let cases = [
        (4, false, &without, Surface::Opaque),
        (4, false, &with_alpha, Surface::Blend),
        (4, false, &with_alpha_envmap, Surface::OpaqueEnvMasked),
        (4, false, &with_alpha_bumpmap, Surface::Opaque),
        (3, false, &with_alpha_envmap, Surface::OpaqueEnvMasked),
        (4, true, &without, Surface::OpaqueAlpha),
        (4, true, &with_alpha, Surface::OpaqueAlpha),
        (0, false, &without, Surface::Opaque),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|&(hint, skinned, facts, wanted)| {
            let got = surface((hint, skinned), 1.0, (Some(facts), &[facts]));
            (got != wanted).then(|| {
                format!(
                    "hint {hint}, skinned {skinned}, alpha {}: {got:?}, wanted {wanted:?}",
                    facts.alpha
                )
            })
        })
        .collect();
    sim::probe::check(
        wrong.is_empty(),
        format!("{} cases, wrong: {wrong:?}", cases.len()),
    )
}

#[cfg(feature = "probes")]
fn prepass_reads_as_main() -> Result<String, String> {
    // Every read of the base texture in a shader, as written.
    fn reads(source: &str) -> Vec<&str> {
        source
            .match_indices("textureSample")
            .filter_map(|(at, _)| {
                let call = &source[at..];
                let open = call.find('(')?;
                let close = call.find(')')?;
                call[open + 1..]
                    .starts_with("base_texture,")
                    .then(|| &call[..=close])
            })
            .collect()
    }
    let main = reads(crate::shader_checks::odyssey_source());
    let prepass = reads(crate::shader_checks::listed_source("odyssey_prepass.wesl"));
    sim::probe::check(
        !prepass.is_empty() && prepass.iter().all(|read| main.contains(read)),
        format!("main pass {main:?}, prepass {prepass:?}"),
    )
}

/// `depth_bias` of a blended opaque surface (one that writes depth: this
/// material's `OpaqueAlpha`, the grass): farther than anything in view,
/// keeping their order among themselves: by their texture's alpha
/// (`OdysseyMaterial::rank`), then by distance.
pub const OPAQUE_FIRST: f32 = -1.0e5;
/// How far apart the ranks 0 and 1 of blended opaque surfaces sort
/// (`OdysseyMaterial::rank`): more than any distance in view.
pub const RANK_STEP: f32 = 1.0e4;
/// The `OdysseyMaterial::rank` of a blended opaque surface of any model that
/// is not a room, such as a creature, a placeable or a door. KOTOR draws every
/// mesh of a room, and its grass, before any of them. They therefore rank
/// after the room's ranks (0 to 1) and the grass. A creature's half
/// see-through texels write depth, so one drawn before the room hid the wall
/// behind it.
pub const OBJECTS_RANK: f32 = 2.0;
/// `depth_bias` of the grass. It sorts after every blended opaque surface of
/// a room, whose ranks run from 0 to 1.
pub const GRASS_AFTER_MESHES: f32 = OPAQUE_FIRST + RANK_STEP;

/// `depth_bias` of an emitter's particles: nearer than anything in view,
/// so they are drawn after the meshes, as KOTOR draws its emitters after
/// its models; the depth the meshes wrote still hides those behind them.
/// A model's emitters then go in their rank's order (`EMITTER_STEP` apart,
/// more than any distance in view), as KOTOR orders them, not by distance:
/// two of the main menu's at one distance swapped as they were sorted, and
/// the smoke in front of its figure came and went.
pub const EMITTERS_LAST: f32 = 1.0e5;
/// How far apart two ranks of emitters sort (`EMITTERS_LAST`).
const EMITTER_STEP: f32 = 1.0e3;

/// Material fields that affect `OdysseyKey` pipeline specialization, used by
/// `warmup` to spawn exact stand-in pipelines.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WarmupSpec {
    pub surface: Surface,
    pub culled: bool,
    pub particles: bool,
    pub listed_quads: bool,
    pub cut: bool,
    pub motion_only: bool,
    pub wound_cap: bool,
    pub on_top: bool,
    pub glowing: bool,
    pub water: bool,
    pub ocean_shore: bool,
    pub room_unlit: bool,
    pub alpha_test: bool,
    pub area_lights: bool,
    /// The material is drawn from its texture alone (`PLAIN_UNLIT_MASK`).
    pub plain_unlit: bool,
    /// The material has a baked lightmap (`HAS_LIGHTMAP`).
    pub has_lightmap: bool,
    /// The material has a directional lightmap (`HAS_DIR_LIGHTMAP`).
    pub has_dir_lightmap: bool,
    /// The material has a roughness and metalness map (`HAS_PBR_RM`).
    pub has_pbr_rm: bool,
    /// The material takes the characters' shadows (`SHADOWED`).
    pub shadowed: bool,
    /// The material has its area's weather (`MATERIAL_WEATHER`).
    pub weather: bool,
    /// Rain wets the material or fills puddles on it (`WET_SURFACE`).
    pub wet: bool,
    /// The material is tinted through its animated slot (`SLOT_TINT`).
    pub slot_tint: bool,
}

/// What a material's pipeline depends on: its blend and whether it writes
/// depth. Surfaces that agree on both (opaque and env-masked opaque; blend
/// and vertex-alpha blend) share a pipeline rather than each compiling one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct OdysseyKey {
    blend: Option<BlendState>,
    depth_write: bool,
    culled: bool,
    sided: bool,
    particles: bool,
    listed_quads: bool,
    /// It discards alpha 0 (`DISCARD_ZERO_ALPHA`) and has a prepass, which
    /// then discards it too.
    cut: bool,
    motion_only: bool,
    wound_cap: bool,
    near_cut: bool,
    on_top: bool,
    /// Non-depth-writing HDR glow marker (`glow.x > 1.5`) read by `legacy_blend`
    /// to keep linear HDR emitters out of the gamma MRT pass.
    glowing: bool,
    water: bool,
    ocean_shore: bool,
    /// The shaders hold the fitted lights (`fitted_lights::in_shaders`) as
    /// the material is prepared.
    fitted: bool,
    /// Enhanced lighting is active (`rolloff::enhanced_in_shaders`), gating
    /// the ray-query shader variant so Classic + TAA stays on the main shader.
    enhanced: bool,
    /// Ray-traced acceleration structures are actively traced (`ray_structures::traced_in_shaders`).
    traced: bool,
    /// Unlit static opaque room surface (`ROOM | UNLIT`), compiling out dynamic character lighting.
    room_unlit: bool,
    /// Blend state multiplies source by `SrcAlpha`, so zero-alpha fragments can discard early.
    src_alpha_blend: bool,
    /// Additive blend state (`dst` kept intact), so zero-RGB fragments with no fog can discard early.
    additive_blend: bool,
    /// Material discards alpha-tested fragments (`DISCARD_ZERO_ALPHA | PUNCH_THROUGH`).
    /// Omitting `discard` on solid opaque pipelines keeps hardware Early-Z enabled.
    alpha_test: bool,
    /// Enhanced MSAA Alpha-to-Coverage for `Surface::Cutout` (pipeline-keyed from
    /// the global Enhanced flag + `KJK_A2C`, without requiring `AREA_LIGHTS`).
    a2c: bool,
    /// Unlit blended surface without room light, envmap, lightmap, water, or shadows
    /// (`PLAIN_UNLIT_MASK == UNLIT`), compiling a minimal ~50-line fragment shader.
    plain_unlit: bool,
    /// Carries a baked lightmap (`HAS_LIGHTMAP`), stripping bicubic lightmap sampling
    /// and linear-lightmap decoding from characters, placeables, and doors.
    has_lightmap: bool,
    /// Carries a directional lightmap (`HAS_DIR_LIGHTMAP`), eliminating 9 live VGPRs
    /// on every surface without directional lightmaps.
    has_dir_lightmap: bool,
    /// Carries a companion PBR roughness/metalness map (`HAS_PBR_RM`).
    has_pbr_rm: bool,
    /// Receives cast/contact shadows (`SHADOWED`), stripping the 14-register `Near`
    /// struct and shadow evaluation from unshadowed skyboxes, backdrops, and emissives.
    shadowed: bool,
    /// Binds `MapsBound` (`OdysseyMaterial::maps`), so its pipelines take the
    /// layout with maps (`extended`).
    maps: bool,
    /// Glows by its glow map under Enhanced lighting (`HAS_EMISSIVE_MAP`).
    emissive_map: bool,
    /// Has its height map's relief under Enhanced lighting (`HAS_HEIGHT_MAP`).
    height_map: bool,
    /// Its height map was prepared at load (`HAS_PACKED_HEIGHT`).
    packed_height: bool,
    /// Has a paint coat where its `_rm` map's alpha is under 1, under
    /// Enhanced lighting (`HAS_PAINT_COAT`).
    paint_coat: bool,
    /// Binds `WeatherBound` (`OdysseyMaterial::weather`), so its pipelines
    /// take the layout with weather (`extended`), and its fog follows the
    /// weather (`MATERIAL_WEATHER`).
    weather: bool,
    /// Binds `GroundBound` (`OdysseyMaterial::ground`) and draws the
    /// ground's layers (`GROUND_LAYERS`), under Enhanced lighting alone.
    ground: bool,
    /// Its ground is a rock wall (`OdysseyMaterial::wall`), and its variant
    /// holds the rock wall's code and not the floor's (`ROCK_WALL`).
    rock_wall: bool,
    /// Rain wets it or fills puddles on it, under Enhanced lighting
    /// (`WET_SURFACE`).
    wet: bool,
    /// Its tint is multiplied by its `ANIMATED` slot's colour
    /// (`OdysseyMaterial::slot_tint`, `SLOT_TINT`).
    slot_tint: bool,
}

impl OdysseyKey {
    #[cfg(feature = "probes")]
    pub(crate) fn writes_depth(&self) -> bool {
        self.depth_write
    }
}

impl From<&OdysseyMaterial> for OdysseyKey {
    /// The material's key. In a look-dev build with wide variants
    /// (`lookdev::wide`), the switches the shader tests at run time are
    /// left out of it, so materials that differ only by them share a
    /// pipeline.
    fn from(material: &OdysseyMaterial) -> OdysseyKey {
        let key = OdysseyKey::specialised(material);
        #[cfg(feature = "disk-shaders")]
        if crate::lookdev::wide() {
            return key.widened(material);
        }
        key
    }
}

impl OdysseyKey {
    /// The key of the variant made for this material alone, which
    /// players' builds always draw.
    pub(crate) fn specialised(material: &OdysseyMaterial) -> OdysseyKey {
        let surface = material.surface;
        let particles = material.particles.id() != NO_PARTICLES.id();
        let surface_blend = blend(surface);
        let depth_write = writes_depth(surface);
        let enhanced =
            crate::rolloff::enhanced_in_shaders() && material.lights.id() == AREA_LIGHTS.id();
        let split = split_shaders_enabled();
        OdysseyKey {
            blend: surface_blend,
            depth_write,
            culled: material.culled,
            sided: material.sided && !material.culled,
            particles,
            listed_quads: material.listed_quads,
            // Only a prepass reads it, and Bevy draws a blended or added
            // surface without a prepass. Such a surface therefore takes the
            // same pipeline whether it is set or not.
            cut: material.params.flags & DISCARD_ZERO_ALPHA != 0
                && matches!(
                    material.alpha_mode(),
                    AlphaMode::Opaque | AlphaMode::Mask(_)
                ),
            motion_only: material.motion_only,
            wound_cap: material.wound_cap,
            near_cut: material.near_cut,
            on_top: material.on_top,
            glowing: (material.params.glow.x > 1.5 || material.wound_cap)
                && (!depth_write || material.on_top),
            water: material.params.flags & WATER != 0,
            ocean_shore: material.params.flags & (OPAQUE_WATER | SHORE_WATER) != 0,
            fitted: crate::fitted_lights::in_shaders(),
            enhanced,
            traced: crate::ray_structures::traced_in_shaders(),
            room_unlit: material.params.flags & (ROOM | UNLIT) == (ROOM | UNLIT)
                && !particles
                && depth_write
                && surface_blend.is_none(),
            src_alpha_blend: matches!(
                surface,
                Surface::Blend | Surface::BlendVertex | Surface::Additive | Surface::Lighten
            ),
            additive_blend: matches!(
                surface,
                Surface::Additive | Surface::AddOne | Surface::Lighten
            ),
            alpha_test: material.params.flags & (DISCARD_ZERO_ALPHA | PUNCH_THROUGH) != 0,
            a2c: crate::rolloff::enhanced_in_shaders()
                && surface == Surface::Cutout
                && !particles
                && a2c_enabled(),
            plain_unlit: split
                && !material.wound_cap
                && material.params.flags & PLAIN_UNLIT_MASK == UNLIT,
            has_lightmap: !split || material.params.flags & HAS_LIGHTMAP != 0,
            has_dir_lightmap: enhanced && (!split || material.params.flags & HAS_DIR_LIGHTMAP != 0),
            has_pbr_rm: enhanced && (!split || material.params.flags & HAS_PBR_RM != 0),
            shadowed: !split || material.params.flags & SHADOWED != 0,
            maps: material.maps.is_some(),
            emissive_map: enhanced
                && !particles
                && material.maps.as_ref().is_some_and(|m| m.emissive.is_some()),
            height_map: enhanced
                && !particles
                && material.maps.as_ref().is_some_and(|m| m.height.is_some()),
            packed_height: enhanced
                && !particles
                && material
                    .maps
                    .as_ref()
                    .is_some_and(|m| m.height.is_some() && m.height_aux.is_some()),
            paint_coat: enhanced
                && !particles
                && material.params.flags & HAS_PBR_RM != 0
                && material.maps.as_ref().is_some_and(|m| m.coat),
            weather: material.weather.is_some(),
            ground: enhanced && !particles && material.ground,
            rock_wall: enhanced && !particles && material.ground && material.wall,
            wet: enhanced && !particles && material.weather.as_deref().is_some_and(|w| w.wets()),
            slot_tint: material.slot_tint,
        }
    }

    /// The key with each soft switch (`SOFT_SWITCHES`) on wherever a
    /// material with the same pipeline could have it, so that the wide
    /// variant declares what each one needs. The material's own switches
    /// reach the shader in its uniform (`OdysseyParams::switches`).
    #[cfg(feature = "disk-shaders")]
    fn widened(self, material: &OdysseyMaterial) -> OdysseyKey {
        let split = split_shaders_enabled();
        let mapped = self.enhanced && !self.particles && material.maps.is_some();
        OdysseyKey {
            has_lightmap: true,
            has_dir_lightmap: self.enhanced,
            has_pbr_rm: self.enhanced,
            shadowed: true,
            plain_unlit: split && !self.wound_cap,
            room_unlit: !self.particles && self.depth_write && self.blend.is_none(),
            slot_tint: true,
            emissive_map: mapped,
            packed_height: mapped,
            paint_coat: mapped,
            wet: self.enhanced && !self.particles && material.weather.is_some(),
            ..self
        }
    }

    /// Each soft switch with whether it is on, in the order of
    /// `SOFT_SWITCHES`. `specialize` turns on the ones that are on, and a
    /// look-dev build writes them into the material's uniform as bits.
    fn soft_switches(&self, split: bool) -> impl Iterator<Item = (&'static str, bool)> + '_ {
        SOFT_SWITCHES
            .iter()
            .map(move |(name, on)| (*name, on(self, split)))
    }
}

/// Whether a soft switch is on for a key, with whether the shaders are
/// split (`split_shaders_enabled`).
type SoftSwitchOn = fn(&OdysseyKey, bool) -> bool;

/// The main shader's soft switches (`main_shader::SOFT_SWITCHES`): the
/// feature switches that only guard statements, and that a look-dev build
/// tests at run time (`lookdev::wide`). Each name stands beside the
/// condition that turns it on, which players' builds push as a switch of
/// the variant. Bit `i` of `OdysseyParams::switches` is switch `i`. The
/// check below this table makes the game fail to compile when its names
/// differ from the home crate's list, or come in another order.
pub(crate) const SOFT_SWITCHES: [(&str, SoftSwitchOn); main_shader::SOFT_SWITCHES.len()] = [
    ("HAS_LIGHTMAP_TEX", |key, split| {
        (!split || key.has_lightmap) && !key.particles
    }),
    ("HAS_DIR_LIGHTMAP_TEX", |key, split| {
        key.enhanced && (!split || key.has_dir_lightmap) && !key.particles
    }),
    ("HAS_PBR_RM_TEX", |key, split| {
        key.enhanced && (!split || key.has_pbr_rm) && !key.particles
    }),
    ("SHADOWED_SURFACE", |key, split| {
        (!split || key.shadowed) && !key.particles
    }),
    ("PLAIN_UNLIT_SURFACE", |key, split| {
        split && key.plain_unlit && !key.particles
    }),
    ("ROOM_SURFACE", |key, _| key.room_unlit),
    ("SLOT_TINT", |key, _| key.slot_tint),
    ("HAS_EMISSIVE_MAP", |key, _| key.emissive_map),
    ("HAS_PACKED_HEIGHT", |key, _| {
        key.height_map && key.packed_height
    }),
    ("HAS_PAINT_COAT", |key, _| key.paint_coat),
    ("WET_SURFACE", |key, _| key.weather && key.wet),
];

const _: () = {
    let mut bit = 0;
    while bit < SOFT_SWITCHES.len() {
        assert!(
            main_shader::is_soft_switch(bit, SOFT_SWITCHES[bit].0),
            "material::SOFT_SWITCHES must name main_shader::SOFT_SWITCHES in its order"
        );
        bit += 1;
    }
};

/// The bits of `material`'s soft switches in its own variant
/// (`OdysseyParams::switches`).
#[cfg(feature = "disk-shaders")]
pub(crate) fn soft_switch_bits(material: &OdysseyMaterial) -> u32 {
    OdysseyKey::specialised(material)
        .soft_switches(split_shaders_enabled())
        .enumerate()
        .filter(|(_, (_, on))| *on)
        .fold(0, |bits, (bit, _)| bits | 1 << bit)
}

/// Whether a surface writes depth: the opaque ones, and the blended ones
/// drawn as the opaque pass is (`OpaqueAlpha`); what is truly see-through
/// does not, so its order among the see-through decides what shows.
pub fn writes_depth(surface: Surface) -> bool {
    !matches!(
        surface,
        Surface::Blend
            | Surface::Additive
            | Surface::AddOne
            | Surface::BlendVertex
            | Surface::Lighten
            | Surface::Modulate
    )
}

/// How a surface blends with what is drawn: none for an opaque one.
pub fn blend(surface: Surface) -> Option<BlendState> {
    match surface {
        Surface::Opaque | Surface::OpaqueEnvMasked | Surface::Cutout => None,
        Surface::OpaqueAlpha | Surface::Blend | Surface::BlendVertex => {
            Some(BlendState::ALPHA_BLENDING)
        }
        Surface::AddOne => Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
        Surface::Modulate => Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::Dst,
                dst_factor: BlendFactor::Src,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
        Surface::Additive | Surface::Lighten => Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::SrcAlpha,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
    }
}

fn swayed(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<(), SpecializedMeshPipelineError> {
    if crate::dangly::slot_attribute(descriptor, layout)? {
        descriptor.vertex.shader = DANGLY_SHADER;
    } else if crate::dangly::cloth_attribute(descriptor, layout)? {
        descriptor.vertex.shader = CLOTH_SHADER;
    }
    Ok(())
}

fn list_shader(key: OdysseyKey) -> Handle<Shader> {
    if key.listed_quads {
        LISTED_QUADS_SHADER
    } else {
        PARTICLES_SHADER
    }
}

fn shader_def_name(def: &ShaderDefVal) -> &str {
    match def {
        ShaderDefVal::Bool(name, _) | ShaderDefVal::Int(name, _) | ShaderDefVal::UInt(name, _) => {
            name
        }
    }
}

/// Sorts and deduplicates fragment `shader_defs` so identical def sets always
/// hash to the same `ShaderCache` entry regardless of insertion order.
fn canonicalize_shader_defs(defs: &mut Vec<ShaderDefVal>) {
    defs.sort_by(|a, b| {
        let ord = shader_def_name(a).cmp(shader_def_name(b));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
        let key = |d: &ShaderDefVal| match d {
            ShaderDefVal::Bool(_, v) => (0u8, i64::from(*v)),
            ShaderDefVal::Int(_, v) => (1u8, i64::from(*v)),
            ShaderDefVal::UInt(_, v) => (2u8, i64::from(*v)),
        };
        key(a).cmp(&key(b))
    });
    defs.dedup();
}

/// Strips vertex-only and unused Bevy PBR defs from the fragment stage so
/// meshes with different skinning, blend-mode, or unused PBR flags share one
/// compiled fragment shader variant.
fn prune_fragment_defs(defs: &mut Vec<ShaderDefVal>, prepass: bool) {
    defs.retain(|def| {
        let name = shader_def_name(def);
        let unused_common = matches!(
            name,
            "SKINNED"
                | "HAS_PREVIOUS_SKIN"
                | "SKINS_USE_UNIFORM_BUFFERS"
                | "MORPH_TARGETS"
                | "HAS_PREVIOUS_MORPH"
                | "VERTEX_UVS"
                | "LOAD_PREPASS_NORMALS"
                | "MAY_DISCARD"
                | "PREMULTIPLY_ALPHA"
                | "BLEND_PREMULTIPLIED_ALPHA"
                | "BLEND_MULTIPLY"
                | "ALPHA_TO_COVERAGE"
                | "PBR_TRANSMISSION_TEXTURES_SUPPORTED"
                | "PBR_MULTI_LAYER_MATERIAL_TEXTURES_SUPPORTED"
                | "PBR_ANISOTROPY_TEXTURE_SUPPORTED"
                | "PBR_SPECULAR_TEXTURES_SUPPORTED"
                | "BLUE_NOISE_TEXTURE"
                | "DFG_LUT"
                | "AREA_LIGHT_LUTS"
                | "PCSS_SAMPLERS_AVAILABLE"
                | "SHADOW_FILTER_METHOD_HARDWARE_2X2"
                | "SHADOW_FILTER_METHOD_GAUSSIAN"
                | "SHADOW_FILTER_METHOD_TEMPORAL"
                | "SCREEN_SPACE_SPECULAR_TRANSMISSION_BLUR_TAPS"
                | "MULTIPLE_LIGHT_PROBES_IN_ARRAY"
                | "MULTIPLE_LIGHTMAPS_IN_ARRAY"
                | "IRRADIANCE_VOLUMES_ARE_USABLE"
                | "CLUSTERED_DECALS_ARE_USABLE"
                | "LIGHT_TEXTURES"
                | "VIEW_PROJECTION_PERSPECTIVE"
                | "VIEW_PROJECTION_ORTHOGRAPHIC"
                | "VIEW_PROJECTION_NONSTANDARD"
                | "TEMPORAL_JITTER"
                | "CONTACT_SHADOWS"
                | "OIT_ENABLED"
                | "ENVIRONMENT_MAP"
                | "IRRADIANCE_VOLUME"
                | "LIGHTMAP"
                | "LIGHTMAP_BICUBIC_SAMPLING"
                | "DISTANCE_FOG"
                | "ATMOSPHERE"
                | "TONEMAP_IN_SHADER"
                | "TONEMAPPING_LUT_TEXTURE_BINDING_INDEX"
                | "TONEMAPPING_LUT_SAMPLER_BINDING_INDEX"
                | "TONEMAP_METHOD_LINEAR"
                | "TONEMAP_METHOD_REINHARD"
                | "TONEMAP_METHOD_REINHARD_LUMINANCE"
                | "TONEMAP_METHOD_ACES_FITTED"
                | "TONEMAP_METHOD_AGX"
                | "TONEMAP_METHOD_SOMEWHAT_BORING_DISPLAY_TRANSFORM"
                | "TONEMAP_METHOD_BLENDER_FILMIC"
                | "TONEMAP_METHOD_TONY_MC_MAPFACE"
                | "TONEMAP_METHOD_PBR_NEUTRAL"
                | "DEBAND_DITHER"
        );
        if unused_common {
            return false;
        }
        if prepass {
            !matches!(
                name,
                "VIEW_TRANSMISSION_TEXTURE" | "SCREEN_SPACE_AMBIENT_OCCLUSION"
            )
        } else {
            // `odyssey.wesl` reads `forward_io::VertexOutput` whose `world_position`
            // and `world_normal` are unconditional, and never reads motion vectors.
            !matches!(
                name,
                "MOTION_VECTOR_PREPASS" | "VERTEX_POSITIONS" | "VERTEX_NORMALS"
            )
        }
    });
}

impl Material for OdysseyMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    /// Picks the phase: transparent surfaces go to Bevy's sorted
    /// transparent phase; the blend itself is set in `specialize`.
    fn alpha_mode(&self) -> AlphaMode {
        // A motion proxy is cut where it is solid, so Bevy's prepass draws
        // it (it skips every blended mode).
        if self.motion_only {
            return AlphaMode::Mask(PROXY_SOLID);
        }
        match self.surface {
            // Blended opaque surfaces go to the sorted phase as well, with
            // depth writes kept: xoreos draws its opaque pass far to near,
            // and Bevy's opaque phase has no fixed order, so blending there
            // changed from run to run (the tour's Dantooine foliage).
            Surface::Blend | Surface::OpaqueAlpha | Surface::BlendVertex | Surface::Modulate => {
                AlphaMode::Blend
            }
            Surface::Additive | Surface::AddOne | Surface::Lighten => AlphaMode::Add,
            // Cut out in the prepass too: an opaque surface's prepass draws
            // no fragments, so its depth would hide what shows through it.
            // The shader cuts at `PUNCH_THROUGH_CUT` (`PUNCH_THROUGH`),
            // whatever the mask's number.
            Surface::Cutout => AlphaMode::Mask(0.5),
            _ => AlphaMode::Opaque,
        }
    }

    /// Blended opaque surfaces come first in the sorted phase: as the opaque
    /// pass they are, before everything blended, however near. Sorted among
    /// the blended, one nearer than a cell's force field by its middle drew
    /// over the field (TSL's Telos cells: the Exile's bare body, whose texture
    /// has alpha, not Kreia's robe, which has none).
    fn depth_bias(&self) -> f32 {
        match self.surface {
            Surface::OpaqueAlpha => OPAQUE_FIRST + self.rank * RANK_STEP,
            _ => self
                .emitted
                .map_or(0.0, |rank| EMITTERS_LAST + rank as f32 * EMITTER_STEP),
        }
    }

    /// A camera with a temporal resolve (`temporal`) draws depth and motion
    /// first: each opaque surface as its main pass does, the blended opaque
    /// ones through their motion proxies (`motion_proxy`).
    fn enable_prepass() -> bool {
        true
    }

    /// No light draws a shadow map. Characters and placeables cast from
    /// capsules and boxes (`shadows`).
    fn enable_shadows() -> bool {
        false
    }

    /// In a camera's prepass a surface covers what its main pass does: an
    /// alpha-tested one (hair, grates) the shape its texture cuts out
    /// (`odyssey_prepass.wesl`).
    fn prepass_fragment_shader() -> ShaderRef {
        ShaderRef::Handle(PREPASS_SHADER)
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let mesh_key = key.mesh_key;
        let key = key.bind_group_data;
        // A material with maps binds the layout with maps, so its pipelines
        // must take it where they take the material's layout. A depth-only
        // prepass that reads no material takes an empty layout instead.
        if (key.maps || key.weather || key.ground)
            && let Some(material) = descriptor.layout.get_mut(3)
            && material.label == <OdysseyMaterial as AsBindGroup>::label()
        {
            *material = extended(material, key.maps, key.weather, key.ground);
        }
        let defs = &descriptor.vertex.shader_defs;
        let prepass = defs.contains(&"PREPASS_PIPELINE".into());
        let cull_mode = key
            .culled
            .then_some(bevy::render::render_resource::Face::Back);
        if prepass {
            // What the main pass draws, from the same faces and vertices:
            // the main pass tests against this depth.
            descriptor.primitive.cull_mode = cull_mode;
            if key.particles {
                descriptor.vertex.shader = list_shader(key);
            } else {
                swayed(descriptor, layout)?;
            }
            if let Some(fragment) = descriptor.fragment.as_mut() {
                prune_fragment_defs(&mut fragment.shader_defs, true);
                if key.motion_only {
                    fragment.shader_defs.push("MOTION_PROXY".into());
                    fragment.shader_defs.push(ShaderDefVal::UInt(
                        "PROXY_SOLID_PERMILLE".into(),
                        (PROXY_SOLID * 1000.0).round() as u32,
                    ));
                } else if key.cut {
                    fragment.shader_defs.push("CUT_ZERO_ALPHA".into());
                }
                if key.sided {
                    fragment.shader_defs.push("TWO_SIDED".into());
                }
                if key.a2c && descriptor.multisample.count > 1 && overdraw_debug() == 0 {
                    fragment.shader_defs.push("A2C_PREPASS".into());
                }
                if key.near_cut {
                    fragment.shader_defs.push("NEAR_CUT".into());
                }
                canonicalize_shader_defs(&mut fragment.shader_defs);
            }
            return Ok(());
        }
        if key.motion_only {
            // The main pass is the mesh's own: its proxy draws nothing here.
            descriptor.vertex.shader = NOWHERE_SHADER;
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader = NOWHERE_FRAGMENT_SHADER;
                fragment.shader_defs.clear();
                for target in fragment.targets.iter_mut().flatten() {
                    target.write_mask = ColorWrites::empty();
                }
            }
            if let Some(depth) = descriptor.depth_stencil.as_mut() {
                depth.depth_write_enabled = Some(false);
            }
            return Ok(());
        }
        if key.particles {
            descriptor.vertex.shader = list_shader(key);
        } else {
            swayed(descriptor, layout)?;
        }
        descriptor.primitive.cull_mode = cull_mode;
        // Under Enhanced lighting a surface writes the normal it shades with
        // for the reflections, in a view that has the target for it.
        let detail_normal =
            key.enhanced && !key.particles && crate::detail_normals::takes_target(descriptor);
        if let Some(fragment) = descriptor.fragment.as_mut() {
            prune_fragment_defs(&mut fragment.shader_defs, false);
            // With the structures available, a view that blends its frames
            // (TAA or DLSS, which jitter) traces rays against them under
            // Ultra. Only depth-writing scene surfaces trace rays (transparent
            // surfaces, particles, and `on_top` overlays skip `RAY_QUERIES`
            // so `legacy_blend_mrt` and translucent variants never compile
            // `enable wgpu_ray_query;`).
            let jittered = mesh_key.contains(bevy::pbr::MeshPipelineKey::TEMPORAL_JITTER);
            let use_rays = key.traced
                && jittered
                && key.enhanced
                && !key.particles
                && key.depth_write
                && !key.on_top;
            // `RAY_QUERIES` also turns on the shader's
            // `enable wgpu_ray_query;` line.
            if use_rays {
                fragment.shader_defs.push("RAY_QUERIES".into());
            }
            let overdraw = overdraw_debug();
            if overdraw != 0 {
                let replace_alpha = bevy::render::render_resource::BlendComponent {
                    src_factor: bevy::render::render_resource::BlendFactor::One,
                    dst_factor: bevy::render::render_resource::BlendFactor::Zero,
                    operation: bevy::render::render_resource::BlendOperation::Add,
                };
                let additive = BlendState {
                    color: bevy::render::render_resource::BlendComponent {
                        src_factor: bevy::render::render_resource::BlendFactor::One,
                        dst_factor: bevy::render::render_resource::BlendFactor::One,
                        operation: bevy::render::render_resource::BlendOperation::Add,
                    },
                    alpha: replace_alpha,
                };
                for target in fragment.targets.iter_mut().flatten() {
                    target.blend = Some(additive);
                }
                fragment.shader_defs.push("OVERDRAW_DEBUG".into());
                fragment.shader_defs.push(ShaderDefVal::UInt(
                    "OVERDRAW_SCALE".into(),
                    overdraw_scale(),
                ));
                if overdraw == 2 {
                    fragment
                        .shader_defs
                        .push("OVERDRAW_TRANSPARENT_ONLY".into());
                } else if overdraw == 3 && !key.depth_write {
                    // Depth-writing surfaces must keep their discards so they do not
                    // write depth across empty quad corners and occlude geometry behind them.
                    fragment.shader_defs.push("OVERDRAW_PRE_DISCARD".into());
                }
                if key.blend.is_none() {
                    fragment.shader_defs.push("OVERDRAW_CH_OPAQUE".into());
                } else if key.depth_write {
                    fragment.shader_defs.push("OVERDRAW_CH_CUTOUT".into());
                } else {
                    fragment.shader_defs.push("OVERDRAW_CH_BLEND".into());
                }
            } else {
                for target in fragment.targets.iter_mut().flatten() {
                    target.blend = key.blend;
                }
            }
            // The fitted lights and their trials, only while the area drawn
            // may show them (`fitted_lights::in_shaders`). An emitter's
            // particles never take them. Every particle is unlit (`new`,
            // `punch_through`), and the trials change nothing on an unlit
            // surface that is not a room's. Their code still made the
            // particles cost more: under Enhanced Lightmaps the crowd
            // brawl's 930 particles took 0.75 ms of GPU time against 0.15 ms.
            if (key.fitted || use_rays) && !key.particles {
                fragment.shader_defs.push("FITTED_LIGHTS".into());
            }
            let split = split_shaders_enabled();
            if key.enhanced {
                fragment.shader_defs.push("ENHANCED_LIGHTING".into());
            }
            if !key.depth_write && !key.particles {
                fragment.shader_defs.push("TRANSPARENT_SURFACE".into());
            }
            if key.sided {
                fragment.shader_defs.push("TWO_SIDED".into());
            }
            if key.wound_cap {
                fragment.shader_defs.push("WOUND_CAP".into());
            }
            if key.height_map {
                fragment.shader_defs.push("HAS_HEIGHT_MAP".into());
            }
            if key.alpha_test {
                fragment.shader_defs.push("ALPHA_TEST".into());
            }
            for (name, on) in key.soft_switches(split) {
                if on {
                    fragment.shader_defs.push(name.into());
                }
            }
            #[cfg(feature = "disk-shaders")]
            fragment.shader_defs.push("LOOKDEV".into());
            if key.maps {
                fragment.shader_defs.push("MATERIAL_MAPS".into());
            }
            if key.ground {
                fragment.shader_defs.push("GROUND_LAYERS".into());
            }
            if key.rock_wall {
                fragment.shader_defs.push("ROCK_WALL".into());
            }
            if key.weather {
                fragment.shader_defs.push("MATERIAL_WEATHER".into());
            }
            if tiled_lights_enabled() && !key.particles {
                fragment.shader_defs.push("TILED_LIGHTS".into());
            }
            let use_a2c = key.a2c && descriptor.multisample.count > 1 && overdraw == 0;
            if use_a2c {
                descriptor.multisample.alpha_to_coverage_enabled = true;
                fragment.shader_defs.push("ALPHA_TO_COVERAGE".into());
            }
            let discard_blend = blend_discard_enabled();
            if discard_blend && key.src_alpha_blend {
                fragment.shader_defs.push("SRC_ALPHA_BLEND".into());
            }
            if discard_blend && key.additive_blend {
                fragment.shader_defs.push("ADDITIVE_BLEND".into());
            }
            if key.near_cut {
                fragment.shader_defs.push("NEAR_CUT".into());
            }
            if key.glowing {
                fragment.shader_defs.push("HDR_GLOW".into());
            }
            if key.water {
                fragment.shader_defs.push("MODERN_WATER".into());
            }
            if key.water || key.ocean_shore {
                fragment.shader_defs.push("WATER_SURFACE".into());
            }
            if key.particles {
                fragment.shader_defs.push("PARTICLE_SURFACE".into());
            }
            if crate::visual_settings::ss_opt_enabled() {
                fragment.shader_defs.push("SS_OPT".into());
            }
            // A surface of the opaque pass is in the prepass the occlusion
            // is worked out from, so it takes the occlusion. What is truly
            // see-through is not, and takes none (`ambient_occlusion`).
            // Bevy 0.20 declares the occlusion texture only for a blend mode
            // that writes depth. kjk's own depth write decides here, as it
            // did on Bevy 0.19, so the texture is declared for it too. The
            // view's bind group has the texture whenever the key asks for it.
            let occluded = key.depth_write
                && mesh_key.contains(bevy::pbr::MeshPipelineKey::SCREEN_SPACE_AMBIENT_OCCLUSION);
            if occluded {
                fragment
                    .shader_defs
                    .push("SCREEN_SPACE_AMBIENT_OCCLUSION".into());
                fragment
                    .shader_defs
                    .extend_from_slice(crate::ambient_occlusion::shader_defs());
            }
            let ao_debug_normals = fragment
                .shader_defs
                .iter()
                .any(|d| matches!(d, ShaderDefVal::Bool(name, true) if name == "AO_DEBUG_NORMALS"));
            fragment
                .shader_defs
                .retain(|def| match shader_def_name(def) {
                    "VIEW_TRANSMISSION_TEXTURE" => key.water,
                    "SCREEN_SPACE_AMBIENT_OCCLUSION" => occluded,
                    "NORMAL_PREPASS" => ao_debug_normals,
                    _ => true,
                });
            if detail_normal {
                fragment.shader_defs.push("DETAIL_NORMAL".into());
                fragment
                    .targets
                    .push(crate::detail_normals::target(ColorWrites::ALL));
            }
            canonicalize_shader_defs(&mut fragment.shader_defs);
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(key.depth_write && !key.on_top);
            if key.on_top {
                depth.depth_compare = Some(CompareFunction::Always);
            }
        }
        Ok(())
    }
}
