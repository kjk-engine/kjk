//! The switches the renderer reads from the environment (`KJK_PBR`,
//! `KJK_SSR`, `KJK_RT_DIRECT` and the others), and the bits the main
//! material packs the enhanced ones into. The views and the passes read
//! them as well as the main material, so they live below it.

use bevy::prelude::*;
use bevy::render::settings::WgpuFeatures;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

/// The area's bake leaves the suns' direct light out of its lightmaps
/// (`LoadedScene::indirect_bake`), so the shader draws the suns over it.
pub const INDIRECT_BAKE_BIT: u32 = 1024;
/// The area shown has a split bake (`split_light`), so plants and placeables
/// with stored light add the live suns too. Older bakes without the suns'
/// direct light keep the look they were approved with.
pub const SPLIT_LIGHT_BIT: u32 = 2048;

/// Whether Phase 4 PBR material response, normal mapping, and directional GI
/// shading are enabled under Enhanced mode (`KJK_PBR=off` disables for A/B).
pub fn pbr_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KJK_PBR").map_or(true, |value| value != "off"))
}

pub fn env_enabled(var: &str) -> bool {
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

/// The seconds `KJK_SHADER_CLOCK` holds the shaders' clock and the water's
/// wave clock at, a debug switch for pixel comparisons
/// (`game_render::shader_clock`).
pub fn shader_clock() -> Option<f32> {
    static CLOCK: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *CLOCK.get_or_init(|| {
        std::env::var("KJK_SHADER_CLOCK")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
    })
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
pub fn overdraw_debug() -> u32 {
    static MODE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("KJK_OVERDRAW_DEBUG").as_deref() {
        Ok("1" | "on") => 1,
        Ok("2") => 2,
        Ok("3") => 3,
        _ => 0,
    })
}

/// Divisor used by `OVERDRAW_DEBUG` (`KJK_OVERDRAW_SCALE`, default `32`, clamped `1..=256`).
pub fn overdraw_scale() -> u32 {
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
pub fn binary_cutout_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_BINARY_CUTOUT"))
}

/// Whether Enhanced lighting gives cut-out textures rescaled mip levels, so that thin cut-outs
/// keep the same coverage at a distance (`TextureIr::rescale_alpha_mips_for_coverage`). It is
/// on unless `KJK_ALPHA_MIP_COVERAGE=off` is set.
pub fn alpha_mip_coverage_enabled() -> bool {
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
pub fn blend_discard_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_BLEND_DISCARD"))
}

/// Whether Enhanced lighting with MSAA draws `Cutout` surfaces with alpha to coverage, which
/// smooths their edges. It is on unless `KJK_A2C=off` is set.
pub fn a2c_enabled() -> bool {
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

pub fn rt_direct_mode_from(phase6: bool, value: Option<&str>) -> RtDirectMode {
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
pub fn merge_rooms_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_MERGE_ROOMS"))
}

/// Whether far room meshes are drawn as their lighter versions
/// (`KJK_ROOM_LODS=off` draws every mesh in full).
pub fn room_lods_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_ROOM_LODS"))
}

/// Whether a solid surface leaves the texture coordinates and the colours it
/// never reads out of the depth prepass (`KJK_SLIM_PREPASS=off` keeps them).
pub fn slim_prepass_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_SLIM_PREPASS"))
}

/// Whether rigid static placeable sub-meshes sharing a material inside one model are merged
/// at spawn (`KJK_MERGE_PROPS=off` disables).
pub fn merge_props_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_MERGE_PROPS"))
}

/// Whether identical immutable meshes are deduplicated across instances for hardware instancing
/// (`KJK_SHARE_MESHES=off` disables).
pub fn share_meshes_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_SHARE_MESHES"))
}

/// Horizontal game-XY cell size in metres for static room mesh merging (`KJK_MERGE_CELL_M`,
/// default `0.0` which merges the whole room per material since rooms are already VIS-culled).
pub fn merge_cell_meters() -> f32 {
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
pub fn prune_room_nodes_enabled() -> bool {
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
pub fn split_shaders_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_SPLIT_SHADERS"))
}

/// Whether main-camera screen-space `32x18` tiled local light culling and
/// precomputed `LightList` category bitmasks are active (`KJK_TILED_LIGHTS=off` disables).
pub fn tiled_lights_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_enabled("KJK_TILED_LIGHTS"))
}

/// The features a card without ray queries lacks. `KJK_RAYS=off` takes
/// them away from the render device as it is made.
pub const RAY_FEATURES: WgpuFeatures = WgpuFeatures::EXPERIMENTAL_RAY_QUERY
    .union(WgpuFeatures::EXPERIMENTAL_RAY_HIT_VERTEX_RETURN)
    .union(WgpuFeatures::EXTENDED_ACCELERATION_STRUCTURE_VERTEX_FORMATS)
    .union(WgpuFeatures::ACCELERATION_STRUCTURE_BINDING_ARRAY);

/// What `KJK_RAYS` asks for: Some(true) for `on`, Some(false) for `off`,
/// and None when it is unset.
pub fn asked() -> Option<bool> {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| match std::env::var("KJK_RAYS").as_deref() {
        Ok("on") => Some(true),
        Ok("off") => Some(false),
        _ => None,
    })
}

/// Whether the structures can be built this run. It is set when the
/// plugins finish (`RayStructuresPlugin::finish`). The material's static
/// functions read it, as they cannot read a resource.
static AVAILABLE: AtomicBool = AtomicBool::new(false);

/// Whether ray-traced acceleration structures are actively traced this frame
/// (`RayQueries::traced`). Material specialization reads it alongside `available()`.
static TRACED_IN_SHADERS: AtomicBool = AtomicBool::new(false);

/// Whether Phase 6 ReSTIR DI (`rt_direct`) is actively shading rooms this frame.
/// Material specialization gates `RT_DIRECT_SHADING` on it so room pipelines under
/// `rt_direct = off/auto` (unforced Enhanced) compile out ReSTIR DI + fitted fallback.
static RT_DIRECT_IN_SHADERS: AtomicBool = AtomicBool::new(false);

/// Whether the pre-main-pass compute shader (`shadow_rays.wesl`) is tracing
/// full-resolution Ultra RT shadow rays for opaque surfaces.
static COMPUTE_SHADOW_RAYS_IN_SHADERS: AtomicBool = AtomicBool::new(false);

/// Whether pre-main-pass compute shadow rays are allowed (`KJK_COMPUTE_SHADOW_RAYS`,
/// default on when HW RT is available; off in `disk-shaders` dev builds where
/// `OdysseyKey::widened` forces inline shader variants).
pub fn compute_shadow_rays_enabled() -> bool {
    if cfg!(feature = "disk-shaders") {
        return false;
    }
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("KJK_COMPUTE_SHADOW_RAYS").map_or(true, |v| {
            let v = v.trim();
            v != "0" && !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("false")
        })
    })
}

/// Shared predicate deciding whether pre-main-pass compute shadow rays are active
/// for a scene camera. Used by `shadow_rays`, `spawn`, `scene_camera`, and `material`
/// so shader specialization, prepass target writes, and compute dispatch stay in lockstep.
pub fn compute_shadow_rays_active_for(
    traced: bool,
    enhanced: bool,
    fitted_in_shaders: bool,
    shadow_debug: bool,
    hdr: bool,
    msaa_off: bool,
) -> bool {
    available()
        && traced
        && enhanced
        && compute_shadow_rays_enabled()
        && !fitted_in_shaders
        && !shadow_debug
        && hdr
        && msaa_off
}

/// Whether the structures can be built this run (`RayQueries::available`).
/// The Odyssey material's layout then has the top-level structure, and a
/// build can read Bevy's buffers.
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

/// Whether ray-traced structures are actively traced (`RayQueries::traced`).
pub fn traced_in_shaders() -> bool {
    TRACED_IN_SHADERS.load(Ordering::Relaxed)
}

/// Records whether ray-traced structures are actively traced for material
/// key specialization.
pub fn set_traced_in_shaders(traced: bool) {
    TRACED_IN_SHADERS.store(traced, Ordering::Relaxed);
}

/// How many times the rooms' merged structures were built since the run
/// started. An area's rooms are built once as it loads. The hub's
/// `ray_structures` counts them, and a redo waits on them (`redo`).
pub static ROOM_BUILDS: AtomicU64 = AtomicU64::new(0);

/// How many times the rooms' merged structures were built since the run
/// started (`ROOM_BUILDS`).
pub fn room_builds() -> u64 {
    ROOM_BUILDS.load(Ordering::Relaxed)
}

/// Whether Phase 6 ReSTIR DI (`rt_direct`) is actively shading rooms.
pub fn rt_direct_in_shaders() -> bool {
    RT_DIRECT_IN_SHADERS.load(Ordering::Relaxed)
}

/// Records whether Phase 6 ReSTIR DI (`rt_direct`) is actively shading rooms.
pub fn set_rt_direct_in_shaders(active: bool) {
    RT_DIRECT_IN_SHADERS.store(active, Ordering::Relaxed);
}

/// Whether pre-main-pass compute shadow rays (`shadow_rays.wesl`) are active in shaders.
pub fn compute_shadow_rays_in_shaders() -> bool {
    COMPUTE_SHADOW_RAYS_IN_SHADERS.load(Ordering::Relaxed)
}

/// Records whether pre-main-pass compute shadow rays (`shadow_rays.wesl`) are active in shaders.
pub fn set_compute_shadow_rays_in_shaders(active: bool) {
    COMPUTE_SHADOW_RAYS_IN_SHADERS.store(active, Ordering::Relaxed);
}

/// Whether the card offers ray queries, whether the structures can be
/// built, and whether they are built and traced this frame. It is in the
/// main world and the render world. The first two are set when the plugins
/// finish, after Bevy has made the render device. `traced` is chosen each
/// frame in the main world (`choose`) and copied to the render world.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct RayQueries {
    /// The render device has `WgpuFeatures::EXPERIMENTAL_RAY_QUERY`.
    pub offered: bool,
    /// The card offers ray queries and `KJK_RAYS` is not `off`. The options
    /// then offer Shadows at Ultra.
    pub available: bool,
    /// The structures are built and traced this frame. They are available,
    /// Shadows is at Ultra or `KJK_RAYS=on` asks for it, and the
    /// anti-aliasing is TAA or DLSS.
    pub traced: bool,
    /// The scene cameras are currently held on the warm-up layer while
    /// pipelines compile (`lifecycle_view::SceneHold`). Structures are kept
    /// empty without rebuilding BLAS/TLAS until the hold lifts.
    pub held: bool,
    /// The backend is Metal. A merged structure's matrices are then written
    /// as Metal reads them (`matrix_bytes`).
    pub metal: bool,
}

/// Notes whether the structures can be built this run (`available`), as
/// the ray structures' setup found (`ray_structures`).
pub fn set_available(on: bool) {
    AVAILABLE.store(on, Ordering::Relaxed);
}

/// Parses `KJK_VULKAN_EXTRA_EXTS` (comma-separated Vulkan device extension names),
/// filtering invalid entries and preserving first-seen order without duplicates.
pub fn parse_vulkan_extra_exts(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() || !trimmed.is_ascii() || trimmed.bytes().any(|b| b == 0) {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}
