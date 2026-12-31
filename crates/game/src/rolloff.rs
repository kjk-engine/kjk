//! The options' Lighting (`display.lighting`), AgX filmic tonemapping,
//! linear HDR bloom, and camera linear-main routing.
//!
//! Under Classic (`LightingMode::Classic`) the world's frame is an 8-bit
//! texture (`Rgba8Unorm`) holding gamma-encoded values from `0` to `1`.
//!
//! Under Enhanced (`LightingMode::Enhanced` / `LightingMode::Baked`) on
//! single-sample cameras (`Msaa::Off`, including TAA, kjk Upscaler, and DLSS),
//! opaque geometry and `HDR_GLOW` emitters render in true linear HDR directly to
//! `ViewTarget` (`Rgba16Float`), while legacy non-depth-writing transparents
//! render through `legacy_blend` (`(accum_colour, transmittance)` -> linear
//! composite). When multi-sample MSAA (`2x`/`4x`) is active, the main pass
//! stays gamma-encoded (`LINEAR_MAIN_BIT` unset) and `DecodeBeforeBloom`
//! converts to linear light right before bloom and tonemapping.
//!
//! Bevy's bloom runs in linear HDR, followed by `RollOffPass` (AgX default,
//! selectable via `KJK_TONEMAP=agx|agx_punchy|aces|rolloff|off`) encoding into
//! sRGB `[0, 1]`, followed by `sharpen`, `video_effect`, and `ui_composite`.

use std::collections::{HashMap, HashSet};

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::camera::Hdr;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_read_only_sized, texture_2d, uniform_buffer, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, FilterMode, FragmentState, Operations,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    TextureFormat, TextureSampleType, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::ShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;
use bevy_post_process::bloom::{Bloom, BloomCompositeMode, BloomPlugin, BloomPrefilter};

use crate::lifecycle_view::SceneCamera;
use crate::lights::AreaLights;
use crate::lost_work::{AllMarks, DrawnMarks, MARKS_BYTES};
use crate::passes::LinearLegacyBlend;
use crate::pipelines::Compiled;
use crate::prepasses::{DeclarePrepassNeeds, DepthCoverage, Need, PrepassNeeds};
use crate::render_options::{
    CONTACT_SHADOWS_BIT, ENHANCED_BIT, LINEAR_MAIN_BIT, MODERN_WATER_BIT, PBR_BIT, RT_DIRECT_BIT,
    INDIRECT_BAKE_BIT, RT_GI_BIT, RT_REFLECTIONS_BIT, SOFT_PARTICLES_BIT, SPLIT_LIGHT_BIT, SSR_BIT,
};
use crate::scene::AreaFogColor;
use crate::ui_composite::{
    Merge, Screens, cached_bind_group, merge_allowed, merge_choice, settings_buffer, write_words,
};

const SHADER: Handle<Shader> = uuid_handle!("b47d0e92-5a1c-4f38-8e6b-91c3d2a7f054");

use std::sync::atomic::{AtomicBool, Ordering};

static ENHANCED_IN_SHADERS: AtomicBool = AtomicBool::new(false);

/// Whether Enhanced lighting is currently active for shader pipeline selection.
pub fn enhanced_in_shaders() -> bool {
    ENHANCED_IN_SHADERS.load(Ordering::Relaxed)
}

pub fn set_enhanced_in_shaders(enhanced: bool) {
    ENHANCED_IN_SHADERS.store(enhanced, Ordering::Relaxed);
}

/// The options' Lighting (`settings`, `display.lighting`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightingMode {
    /// The frame's values go from 0 to 1, as the games' did.
    #[default]
    Classic,
    /// True linear HDR main pass, linear bloom, and filmic tonemapping.
    Enhanced,
    /// Enhanced, with kjk's baked lightmaps from the lighting download
    /// (`lighting_bakes`). An area takes the bake as it loads, so a change
    /// to or from it applies when the player next starts or loads a game or
    /// enters a new area (`settings::Settings::lighting`).
    Baked,
}

impl LightingMode {
    /// The lighting named by a value from the settings file.
    pub fn named(value: &str) -> LightingMode {
        match value {
            "enhanced" => LightingMode::Enhanced,
            crate::lighting_bakes::SETTING_VALUE => LightingMode::Baked,
            _ => LightingMode::Classic,
        }
    }

    /// Whether Enhanced linear HDR / tonemapping is active.
    pub fn enhanced(self) -> bool {
        matches!(self, LightingMode::Enhanced | LightingMode::Baked)
    }
}

/// The environment variable that lights one run with the Lighting it names,
/// whatever the options hold: `classic`, `enhanced`, or `baked` for
/// Enhanced Lightmaps. `kjk --lighting` sets it, and the level editor's Play
/// passes it. The settings file is not changed, so the next run without it
/// is lit as the options say again.
pub const LIGHTING_VAR: &str = "KJK_LIGHTING";

/// The values `LIGHTING_VAR` takes, as the settings file writes them.
pub const LIGHTING_VALUES: [&str; 3] =
    ["classic", "enhanced", crate::lighting_bakes::SETTING_VALUE];

/// The Lighting a program chose while it runs (`force`), which counts before
/// `LIGHTING_VAR`.
static CHOSEN: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);

/// Lights the rest of the run with `value`, one of `LIGHTING_VALUES`, in
/// place of `LIGHTING_VAR` and the options, as kjk Studio's `lighting`
/// command does. The next area drawn shows it. Returns the value as
/// `LIGHTING_VALUES` writes it.
pub fn force(value: &str) -> Result<&'static str, String> {
    let known = LIGHTING_VALUES
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(value.trim()))
        .ok_or_else(|| format!("{value} names no lighting: give classic, enhanced or baked"))?;
    *CHOSEN
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(known);
    Ok(known)
}

/// The value of `display.lighting` that this run is lit with in place of the
/// options: the one `force` chose, else the one `LIGHTING_VAR` gives. `None`
/// when neither chose, or the variable names none of `LIGHTING_VALUES`,
/// which leaves the options' own value.
pub fn forced() -> Option<&'static str> {
    if let Some(chosen) = *CHOSEN
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        return Some(chosen);
    }
    static FORCED: std::sync::LazyLock<Option<&'static str>> = std::sync::LazyLock::new(|| {
        let value = std::env::var(LIGHTING_VAR).ok()?;
        let known = LIGHTING_VALUES
            .into_iter()
            .find(|known| known.eq_ignore_ascii_case(value.trim()));
        if known.is_none() {
            bevy::log::warn!(
                "{LIGHTING_VAR}={value} names no lighting, so the options' Lighting is used: give classic, enhanced or baked"
            );
        }
        known
    });
    *FORCED
}

/// On a scene camera whose HDR frame is tonemapped into `[0, 1]` sRGB.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct RollOff;

/// On an Enhanced scene camera using multi-sample MSAA (`2x`/`4x`), whose
/// resolved main pass stays gamma-encoded and converts to linear before bloom.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct DecodeBeforeBloom;

/// On a Classic-lighting scene camera using DLSS (`Hdr` float target), which
/// decodes gamma to linear before DLSS (`PreNeuralSlot`) and re-encodes back
/// to Classic sRGB `[0, 1]` after DLSS (`RollOffPass`).
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct ClassicDlssGuard;

/// Whether the Classic + DLSS linear guard should be active on this camera.
pub(crate) fn classic_dlss_guard_active(lighting: LightingMode, hdr: bool, dlss: bool) -> bool {
    !lighting.enhanced() && hdr && dlss
}

#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn tonemap_mode_from(value: Option<&str>) -> u32 {
    value.map_or(0, |v| {
        crate::visual_settings::TonemapMode::named(v).as_u32()
    })
}

/// The glow around what is brighter than white in linear HDR.
///
/// Un-tonemapped / roll-off modes (`Off`, `RollOff`) pass linear values
/// straight through `encode_22` (`pow(x, 1/2.2)`), which strongly amplifies tiny
/// low-frequency bloom tails near 0. Use a tighter threshold and lower
/// low-frequency spread there to match v0.23's crisp gamma-space bloom.
fn bloom(intensity: f32, tonemap: crate::visual_settings::TonemapMode) -> Bloom {
    let classic_curve = matches!(
        tonemap,
        crate::visual_settings::TonemapMode::RollOff | crate::visual_settings::TonemapMode::Off
    );
    if classic_curve {
        Bloom {
            intensity: intensity * 0.55,
            low_frequency_boost: 0.10,
            composite_mode: BloomCompositeMode::Additive,
            prefilter: BloomPrefilter {
                threshold: 1.35,
                threshold_softness: 0.02,
            },
            ..Bloom::OLD_SCHOOL
        }
    } else {
        Bloom {
            intensity: intensity * 0.78,
            low_frequency_boost: 0.20,
            composite_mode: BloomCompositeMode::Additive,
            prefilter: BloomPrefilter {
                threshold: 1.25,
                threshold_softness: 0.04,
            },
            ..Bloom::OLD_SCHOOL
        }
    }
}

pub(crate) fn apply_initial_to_camera(
    camera: &mut EntityCommands,
    lighting: Option<&LightingMode>,
    visual: &crate::visual_settings::VisualSettings,
    hdr: bool,
    msaa: Msaa,
    dlss: bool,
) {
    let enhanced = lighting.is_some_and(|l| l.enhanced());
    let wanted = enhanced && hdr;
    let wanted_legacy = wanted && msaa == Msaa::Off;
    let wanted_decode = wanted && msaa != Msaa::Off;
    let wanted_classic_guard = lighting.is_some_and(|l| classic_dlss_guard_active(*l, hdr, dlss));
    if wanted {
        camera.insert(RollOff);
        if visual.bloom_strength > 0.0 {
            camera.insert(bloom(visual.bloom_strength, visual.tonemap));
        }
    }
    if wanted_legacy {
        camera.insert(LinearLegacyBlend);
    }
    if wanted_decode {
        camera.insert(DecodeBeforeBloom);
    }
    if wanted_classic_guard {
        camera.insert(ClassicDlssGuard);
    }
}

pub struct RollOffPlugin;

impl Plugin for RollOffPlugin {
    fn build(&self, app: &mut App) {
        crate::ui_composite::load_over_shader(app);
        crate::tone::load(app);
        load_internal_asset!(app, SHADER, "rolloff.wesl", crate::shader_checks::wesl);
        app.init_resource::<LightingMode>()
            .add_plugins((
                ExtractComponentPlugin::<RollOff>::default(),
                ExtractComponentPlugin::<DecodeBeforeBloom>::default(),
                ExtractComponentPlugin::<ClassicDlssGuard>::default(),
                BloomPlugin,
            ))
            .add_systems(
                Last,
                (
                    mark.in_set(DeclarePrepassNeeds),
                    tell_shader,
                    sync_clear_color,
                )
                    .after(crate::temporal::Applied),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<FusedPostViews>()
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::Prepare))
            .configure_sets(
                Core3d,
                crate::passes::EyesPass
                    .after(DecodeLinearPass)
                    .before(bevy_post_process::bloom::bloom),
            )
            .add_systems(
                Core3d,
                (
                    decode_pass
                        .in_set(Core3dSystems::PostProcess)
                        .in_set(DecodeLinearPass)
                        .before(bevy_post_process::bloom::bloom),
                    classic_dlss_decode
                        .in_set(crate::exposure::PreNeuralSlot)
                        .in_set(ClassicDlssDecodePass),
                    pass.in_set(Core3dSystems::PostProcess)
                        .in_set(RollOffPass)
                        .after(bevy_post_process::bloom::bloom)
                        .before(crate::video_effect::VideoEffectPass),
                    classic_dlss_encode
                        .in_set(Core3dSystems::PostProcess)
                        .in_set(RollOffPass)
                        .after(bevy_post_process::bloom::bloom)
                        .before(crate::video_effect::VideoEffectPass),
                ),
            );
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct DecodeLinearPass;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ClassicDlssDecodePass;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct RollOffPass;

type MarkedCamera = (
    Entity,
    Has<Hdr>,
    &'static Msaa,
    Has<RollOff>,
    Option<&'static mut Bloom>,
    Has<LinearLegacyBlend>,
    Has<DecodeBeforeBloom>,
    Has<ClassicDlssGuard>,
);

/// Whether Phase 6 live ReSTIR DI fitted-light + twin-sun shading is active
/// for the active `lighting`, area (`baked`), RT trace state (`traced`), and `mode`.
pub fn rt_direct_active_for(
    lighting: LightingMode,
    baked: bool,
    traced: bool,
    mode: crate::render_options::RtDirectMode,
) -> bool {
    if !traced {
        return false;
    }
    match mode {
        crate::render_options::RtDirectMode::Off => false,
        // Only synthesize live direct lighting for unbaked areas when Enhanced Lightmaps
        // (`LightingMode::Baked`) is selected; plain `Enhanced` keeps BioWare's lightmaps.
        crate::render_options::RtDirectMode::Auto => lighting == LightingMode::Baked && !baked,
        crate::render_options::RtDirectMode::All => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn mark(
    lighting: Res<LightingMode>,
    temporal: Option<Res<crate::temporal::Temporal>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    queries: Option<Res<crate::render_options::RayQueries>>,
    primary: crate::scene::PrimaryScene,
    mut cameras: Query<MarkedCamera, SceneCamera>,
    mut needs: ResMut<PrepassNeeds>,
    mut commands: Commands,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let traced = queries.is_some_and(|q| q.traced);
    let baked = crate::light_mode::untraced_or_expected(primary.get());
    let rt_needs = traced
        && (rt_direct_active_for(*lighting, baked, traced, visual.rt_direct) || visual.rt_gi);
    let overdraw = crate::render_options::overdraw_debug() != 0;
    let bloom_wanted = !overdraw && visual.bloom_strength > 0.0;
    let linear_upscaler = temporal.is_some_and(|t| {
        matches!(
            t.used,
            crate::temporal::Antialias::Upscale(
                crate::temporal::Upscaler::Dlss | crate::temporal::Upscaler::Fsr,
                _
            )
        )
    });
    for (camera, hdr, msaa, rolled, existing_bloom, legacy, decoded, classic_guarded) in
        &mut cameras
    {
        let wanted = lighting.enhanced() && hdr;
        let wanted_legacy = wanted && *msaa == Msaa::Off;
        let wanted_decode = !overdraw && wanted && *msaa != Msaa::Off;
        let wanted_classic_guard =
            !overdraw && classic_dlss_guard_active(*lighting, hdr, linear_upscaler);

        if wanted_legacy && (visual.contact_shadows || visual.modern_water || visual.soft_particles)
        {
            needs.declare(
                "phase5 depth",
                Need {
                    depth: DepthCoverage::Full,
                    normals: false,
                    motion: false,
                },
            );
        }
        if wanted_legacy && rt_needs {
            needs.declare(
                "phase6 rt",
                Need {
                    depth: DepthCoverage::Full,
                    normals: true,
                    motion: true,
                },
            );
        }

        // A camera may be gone by the time this is applied.
        if wanted && !rolled {
            commands.entity(camera).try_insert(RollOff);
        }
        if !wanted && rolled {
            commands.entity(camera).try_remove::<RollOff>();
        }
        if wanted && bloom_wanted {
            let target = bloom(visual.bloom_strength, visual.tonemap);
            if let Some(mut existing) = existing_bloom {
                if (existing.intensity - target.intensity).abs() > 1e-5
                    || (existing.low_frequency_boost - target.low_frequency_boost).abs() > 1e-5
                    || (existing.prefilter.threshold - target.prefilter.threshold).abs() > 1e-5
                    || (existing.prefilter.threshold_softness - target.prefilter.threshold_softness)
                        .abs()
                        > 1e-5
                {
                    existing.intensity = target.intensity;
                    existing.low_frequency_boost = target.low_frequency_boost;
                    existing.prefilter = target.prefilter;
                }
            } else {
                commands.entity(camera).try_insert(target);
            }
        } else if existing_bloom.is_some() {
            commands.entity(camera).try_remove::<Bloom>();
        }
        if wanted_legacy && !legacy {
            commands.entity(camera).try_insert(LinearLegacyBlend);
        }
        if !wanted_legacy && legacy {
            commands.entity(camera).try_remove::<LinearLegacyBlend>();
        }
        if wanted_decode && !decoded {
            commands.entity(camera).try_insert(DecodeBeforeBloom);
        }
        if !wanted_decode && decoded {
            commands.entity(camera).try_remove::<DecodeBeforeBloom>();
        }
        if wanted_classic_guard && !classic_guarded {
            commands.entity(camera).try_insert(ClassicDlssGuard);
        }
        if !wanted_classic_guard && classic_guarded {
            commands.entity(camera).try_remove::<ClassicDlssGuard>();
        }
    }
}

/// Whether the main 3D pass draws in true linear HDR on `SceneCamera`.
///
/// True when Enhanced (or Enhanced Lightmaps) is active and the scene camera
/// uses single-sample (`Msaa::Off`, including TAA / kjk Upscaler / DLSS). When
/// multi-sample MSAA (2x/4x) is active, the main pass stays gamma-encoded to
/// avoid multi-sample transmissive conflicts and converts to linear before bloom.
pub fn linear_main_active(
    lighting: Option<&LightingMode>,
    cameras: &Query<&Msaa, SceneCamera>,
) -> bool {
    lighting.is_some_and(|l| l.enhanced())
        && cameras.iter().next().is_some_and(|msaa| *msaa == Msaa::Off)
}

#[allow(clippy::too_many_arguments)]
fn tell_shader(
    lighting: Res<LightingMode>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    queries: Option<Res<crate::render_options::RayQueries>>,
    primary: crate::scene::PrimaryScene,
    cameras: Query<&Msaa, SceneCamera>,
    area: Option<ResMut<AreaLights>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(mut area) = area else {
        ENHANCED_IN_SHADERS.store(lighting.enhanced(), Ordering::Relaxed);
        return;
    };
    ENHANCED_IN_SHADERS.store(lighting.enhanced(), Ordering::Relaxed);
    let visual = crate::visual_settings::active(visual.as_deref());
    let visual_scales =
        crate::visual_settings::pack_visual_scales(visual.pbr_specular, visual.ao_strength);
    let enhanced = if lighting.enhanced() {
        let linear_on = linear_main_active(Some(&lighting), &cameras);
        let linear = if linear_on { LINEAR_MAIN_BIT } else { 0 };
        let pbr = if visual.pbr { PBR_BIT } else { 0 };
        let cs = if visual.contact_shadows {
            CONTACT_SHADOWS_BIT
        } else {
            0
        };
        let water = if visual.modern_water {
            MODERN_WATER_BIT
        } else {
            0
        };
        let ssr = if visual.ssr_quality != crate::visual_settings::SsrQuality::Off {
            SSR_BIT
        } else {
            0
        };
        let soft = if visual.soft_particles {
            SOFT_PARTICLES_BIT
        } else {
            0
        };
        let traced = linear_on && queries.is_some_and(|q| q.traced);
        let baked = crate::light_mode::untraced_or_expected(primary.get());
        let rt_direct = if rt_direct_active_for(*lighting, baked, traced, visual.rt_direct) {
            RT_DIRECT_BIT
        } else {
            0
        };
        let indirect = if primary.get().is_some_and(|s| s.baked && s.indirect_bake) {
            match primary.get().is_some_and(|s| s.relight.is_some()) {
                true => INDIRECT_BAKE_BIT | SPLIT_LIGHT_BIT,
                false => INDIRECT_BAKE_BIT,
            }
        } else {
            0
        };
        let rt_gi = if traced && visual.rt_gi { RT_GI_BIT } else { 0 };
        let rt_refl = if traced && visual.rt_reflections {
            RT_REFLECTIONS_BIT
        } else {
            0
        };
        ENHANCED_BIT | linear | pbr | cs | water | ssr | soft | rt_direct | rt_gi | rt_refl | indirect
    } else {
        0
    };
    let dark_room_light = if lighting.enhanced() {
        visual.dark_room_light
    } else {
        0.0
    };
    if area.0.enhanced != enhanced
        || area.0.visual_scales != visual_scales
        || (area.0.sun_color.w - dark_room_light).abs() > 1e-6
    {
        area.0.enhanced = enhanced;
        area.0.visual_scales = visual_scales;
        area.0.sun_color.w = dark_room_light;
        area.upload(&mut buffers);
    }
}

/// Keep `ClearColor` aligned with the active main-pass encoding (`ViewTarget`
/// converts `ClearColor` via `Srgba` because `scene::encoded_view` sets
/// `CompositingSpace::Srgb`). Under `linear_main_active`, passing `fog^2.2`
/// clears the `Rgba16Float` target to exact linear `decode_22(fog)`.
fn sync_clear_color(
    lighting: Res<LightingMode>,
    cameras: Query<&Msaa, SceneCamera>,
    fog: Option<Res<AreaFogColor>>,
    mut clear: ResMut<ClearColor>,
) {
    if crate::render_options::overdraw_debug() != 0 {
        if clear.0 != Color::BLACK {
            clear.0 = Color::BLACK;
        }
        return;
    }
    let Some(fog) = fog else { return };
    let [r, g, b] = fog.0;
    let expected = if linear_main_active(Some(&lighting), &cameras) {
        Color::srgb(r.powf(2.2), g.powf(2.2), b.powf(2.2))
    } else {
        Color::srgb(r, g, b)
    };
    if clear.0 != expected {
        clear.0 = expected;
    }
}

/// Views whose `ui_composite` post-process pass was fused into `rolloff::pass`
/// or `sharpen::sharpen` on this frame, so standalone `ui_composite` skips.
#[derive(Resource, Default)]
pub(crate) struct FusedPostViews {
    pub composited: HashSet<RetainedViewEntity>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LayoutKind {
    Decode,
    Tonemap,
    TonemapUi,
}

/// One of the shader's full-screen pipelines: its label, its entry point,
/// and which bind-group layout / shader defines it compiles against.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Transfer {
    label: &'static str,
    entry: &'static str,
    layout: LayoutKind,
}

/// The tonemap from linear HDR into sRGB `[0, 1]`.
const ROLL_OFF: Transfer = Transfer {
    label: "roll_off",
    entry: "fragment",
    layout: LayoutKind::Tonemap,
};
/// Fused tonemap + UI composite + brightness gamma (used when sharpening is off).
const ROLL_OFF_UI: Transfer = Transfer {
    label: "roll_off_ui",
    entry: "fragment_ui",
    layout: LayoutKind::TonemapUi,
};
/// The gamma-encoded frame decoded to linear light.
const DECODE: Transfer = Transfer {
    label: "decode_linear",
    entry: "decode_linear",
    layout: LayoutKind::Decode,
};
/// The linear frame encoded back to Classic's values after DLSS.
const ENCODE_CLASSIC: Transfer = Transfer {
    label: "encode_classic_srgb",
    entry: "encode_classic_srgb",
    layout: LayoutKind::Decode,
};

/// The pass's bindings and cached pipelines for each target format.
#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    ui_layout: BindGroupLayoutDescriptor,
    decode_layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    ids: HashMap<(Transfer, TextureFormat), CachedRenderPipelineId>,
}

impl Pipeline {
    /// The pipeline of `transfer` into `format`, queued the first time it
    /// is asked for.
    fn id(
        &mut self,
        cache: &PipelineCache,
        transfer: Transfer,
        format: TextureFormat,
    ) -> CachedRenderPipelineId {
        let (layout, shader_defs) = match transfer.layout {
            LayoutKind::Decode => (&self.decode_layout, Vec::new()),
            LayoutKind::Tonemap => (&self.layout, Vec::new()),
            LayoutKind::TonemapUi => (&self.ui_layout, vec![ShaderDefVal::from("FUSE_UI")]),
        };
        *self.ids.entry((transfer, format)).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some(transfer.label.into()),
                layout: vec![layout.clone()],
                vertex: self.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: SHADER,
                    shader_defs,
                    entry_point: Some(transfer.entry.into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        })
    }
}

#[derive(Component)]
struct PipelineId {
    base: CachedRenderPipelineId,
    ui: CachedRenderPipelineId,
}

#[derive(Component)]
struct DecodePipelineId(CachedRenderPipelineId);

#[derive(Component)]
struct EncodeClassicPipelineId(CachedRenderPipelineId);

fn init(
    mut commands: Commands,
    device: Res<RenderDevice>,
    fullscreen: Res<FullscreenShader>,
    cache: Res<PipelineCache>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "roll_off",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<UVec4>(false),
                storage_buffer_read_only_sized(false, std::num::NonZeroU64::new(MARKS_BYTES)),
            ),
        ),
    );
    let ui_layout = BindGroupLayoutDescriptor::new(
        "roll_off_ui",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer_sized(false, std::num::NonZeroU64::new(48)),
                storage_buffer_read_only_sized(false, std::num::NonZeroU64::new(MARKS_BYTES)),
            ),
        ),
    );
    let decode_layout = BindGroupLayoutDescriptor::new(
        "decode_linear",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    // The frame is the target's size: each pixel read as it is.
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Nearest,
        min_filter: FilterMode::Nearest,
        ..SamplerDescriptor::default()
    });
    let mut pipeline = Pipeline {
        layout,
        ui_layout,
        decode_layout,
        sampler,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
    };
    // Every pass here runs only on an HDR camera, whose frame is always
    // `Rgba16Float`. Queued now, the pipelines compile while kjk starts, so
    // a switch of the Lighting during play finds them ready and no frame
    // reaches the screen without its tonemap.
    for transfer in [ROLL_OFF, ROLL_OFF_UI, DECODE, ENCODE_CLASSIC] {
        pipeline.id(&cache, transfer, TextureFormat::Rgba16Float);
    }
    commands.insert_resource(pipeline);
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    device: Res<RenderDevice>,
    live_views: Option<Res<crate::view_cache::LiveViews>>,
    mut marks: Local<AllMarks>,
    views: Query<(Entity, &ExtractedView), With<RollOff>>,
    decode_views: Query<
        (Entity, &ExtractedView),
        Or<(With<DecodeBeforeBloom>, With<ClassicDlssGuard>)>,
    >,
    encode_classic_views: Query<(Entity, &ExtractedView), With<ClassicDlssGuard>>,
) {
    marks.prune(live_views.as_deref());
    for (entity, view) in &views {
        let base = pipeline.id(&cache, ROLL_OFF, view.target_format);
        let ui = pipeline.id(&cache, ROLL_OFF_UI, view.target_format);
        let marks = marks.of(view.retained_view_entity, &device);
        commands
            .entity(entity)
            .insert((PipelineId { base, ui }, marks));
    }
    for (entity, view) in &decode_views {
        let id = pipeline.id(&cache, DECODE, view.target_format);
        commands.entity(entity).insert(DecodePipelineId(id));
    }
    for (entity, view) in &encode_classic_views {
        let id = pipeline.id(&cache, ENCODE_CLASSIC, view.target_format);
        commands.entity(entity).insert(EncodeClassicPipelineId(id));
    }
}

#[allow(clippy::too_many_arguments)]
fn run_fullscreen_transfer(
    label: &'static str,
    extracted: &ExtractedView,
    camera: &ExtractedCamera,
    target: &ViewTarget,
    render: &RenderPipeline,
    pipeline: &Pipeline,
    cache: &PipelineCache,
    device: &RenderDevice,
    bind_groups: &mut HashMap<RetainedViewEntity, Vec<(TextureViewId, BindGroup)>>,
    ctx: &mut RenderContext,
) {
    if !camera.hdr {
        return;
    }
    let post = target.post_process_write();
    let view_bgs = bind_groups
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| Vec::with_capacity(4));
    let source_id = post.source.id();
    let bindings = if let Some(pos) = view_bgs.iter().position(|(k, _)| *k == source_id) {
        let last = view_bgs.len() - 1;
        if pos != last {
            view_bgs.swap(pos, last);
        }
        &view_bgs[last].1
    } else {
        if view_bgs.len() >= 4 {
            view_bgs.remove(0);
        }
        view_bgs.push((
            source_id,
            device.create_bind_group(
                label,
                &cache.get_bind_group_layout(&pipeline.decode_layout),
                &BindGroupEntries::sequential((post.source, &pipeline.sampler)),
            ),
        ));
        &view_bgs[view_bgs.len() - 1].1
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), label);
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}

type ViewBindGroups = HashMap<RetainedViewEntity, Vec<(TextureViewId, BindGroup)>>;

fn decode_pass(
    view: ViewQuery<
        (
            &ExtractedView,
            &ExtractedCamera,
            &ViewTarget,
            &DecodePipelineId,
        ),
        With<DecodeBeforeBloom>,
    >,
    pipeline: Res<Pipeline>,
    compiled: Res<Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    (live_views, mut bind_groups): (
        Option<Res<crate::view_cache::LiveViews>>,
        Local<ViewBindGroups>,
    ),
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut bind_groups, live_views.as_deref());
    let (extracted, camera, target, id) = view.into_inner();
    let Some(render) = compiled.render(&cache, id.0) else {
        return;
    };
    run_fullscreen_transfer(
        "decode_linear",
        extracted,
        camera,
        target,
        render,
        &pipeline,
        &cache,
        &device,
        &mut bind_groups,
        &mut ctx,
    );
}

/// A Classic + DLSS camera's view, with both of the guard's pipelines.
type ClassicDlssView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static DecodePipelineId,
    &'static EncodeClassicPipelineId,
);

/// The Classic + DLSS guard's decode and encode, only once both are
/// compiled. A decode without its encode would leave the frame in linear
/// light, and an encode without its decode would encode it twice.
fn classic_dlss_pair<'a>(
    compiled: &Compiled,
    cache: &'a PipelineCache,
    decode: &DecodePipelineId,
    encode: &EncodeClassicPipelineId,
) -> Option<(&'a RenderPipeline, &'a RenderPipeline)> {
    match (
        compiled.render(cache, decode.0),
        compiled.render(cache, encode.0),
    ) {
        (Some(decode), Some(encode)) => Some((decode, encode)),
        _ => None,
    }
}

fn classic_dlss_decode(
    view: ViewQuery<ClassicDlssView, With<ClassicDlssGuard>>,
    pipeline: Res<Pipeline>,
    compiled: Res<Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    (live_views, mut bind_groups): (
        Option<Res<crate::view_cache::LiveViews>>,
        Local<ViewBindGroups>,
    ),
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut bind_groups, live_views.as_deref());
    let (extracted, camera, target, decode, encode) = view.into_inner();
    let Some((render, _)) = classic_dlss_pair(&compiled, &cache, decode, encode) else {
        return;
    };
    run_fullscreen_transfer(
        "classic_dlss_decode",
        extracted,
        camera,
        target,
        render,
        &pipeline,
        &cache,
        &device,
        &mut bind_groups,
        &mut ctx,
    );
}

fn classic_dlss_encode(
    view: ViewQuery<ClassicDlssView, With<ClassicDlssGuard>>,
    pipeline: Res<Pipeline>,
    compiled: Res<Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    (live_views, mut bind_groups): (
        Option<Res<crate::view_cache::LiveViews>>,
        Local<ViewBindGroups>,
    ),
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut bind_groups, live_views.as_deref());
    let (extracted, camera, target, decode, encode) = view.into_inner();
    let Some((_, render)) = classic_dlss_pair(&compiled, &cache, decode, encode) else {
        return;
    };
    run_fullscreen_transfer(
        "classic_dlss_encode",
        extracted,
        camera,
        target,
        render,
        &pipeline,
        &cache,
        &device,
        &mut bind_groups,
        &mut ctx,
    );
}

struct ViewRollOffCache {
    uniform_buf: Buffer,
    ui_uniform_buf: Buffer,
    bind_groups: Vec<(TextureViewId, BindGroup)>,
    ui_bind_groups: Vec<([TextureViewId; 3], BindGroup)>,
}

type RollOffView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static PipelineId,
    &'static DrawnMarks,
    Option<&'static crate::sharpen::Sharpen>,
    Option<&'static crate::ui_composite::UiComposite>,
    Has<crate::video_effect::VideoGrade>,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<RollOffView, With<RollOff>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    pipeline: Res<Pipeline>,
    compiled: Res<Compiled>,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut fused: ResMut<FusedPostViews>,
    active_fg: Option<Res<crate::frame_gen::ActiveFrameGen>>,
    night_eye: Option<Res<crate::night_eye::NightEye>>,
    live_views: Option<Res<crate::view_cache::LiveViews>>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewRollOffCache>>,
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut view_cache, live_views.as_deref());
    let (extracted, camera, target, id, marks, sharpen, ui, has_video_grade) = view.into_inner();
    let recorded = marks.take_recorded();
    let view_key = extracted.retained_view_entity;
    fused.composited.remove(&view_key);
    // An 8-bit frame has no value above 1, so there is nothing to tonemap.
    if !camera.hdr {
        return;
    }
    let overdraw = crate::render_options::overdraw_debug() != 0;
    // When sharpening runs, it comes after this pass and draws the screens
    // itself. Otherwise (Enhanced MSAA, or a sharpening strength of 0) this
    // pass draws them.
    let sharpen_active = !overdraw && sharpen.is_some_and(|s| s.strength > 0.0);
    let fg_hudless = active_fg.as_deref().is_some_and(|fg| fg.hudless());
    let choice = merge_choice(
        tonemap_draws_screens(merge_allowed(has_video_grade, fg_hudless), sharpen_active),
        ui,
    );
    let drawn = match (choice, ui) {
        (Merge::Draw, Some(ui)) => Screens::find(ui, &images),
        _ => None,
    };
    // Until the merged pipeline is compiled, the plain tonemap runs and the
    // composite's own pass draws the screens.
    let merged_render = drawn.as_ref().and_then(|_| compiled.render(&cache, id.ui));
    let drawn = drawn.filter(|_| merged_render.is_some());
    let Some(render) = merged_render.or_else(|| compiled.render(&cache, id.base)) else {
        return;
    };
    let label = if drawn.is_some() {
        "roll_off_ui"
    } else {
        "roll_off"
    };
    if drawn.is_some() || choice == Merge::Nothing {
        fused.composited.insert(view_key);
    }

    let visual = crate::visual_settings::active(visual.as_deref());
    let (tonemap_mode, exposure_scale) = if overdraw {
        (5u32, 1.0_f32)
    } else {
        (visual.tonemap.as_u32(), 2.0_f32.powf(visual.exposure_bias))
    };
    let [eye, eye_colour] = night_eye
        .filter(|_| !overdraw)
        .map_or([0; 2], |eye| eye.words());
    let tonemap = [
        tonemap_mode | (recorded << 8),
        exposure_scale.to_bits(),
        eye,
        eye_colour,
    ];

    let entry = view_cache
        .entry(view_key)
        .or_insert_with(|| ViewRollOffCache {
            uniform_buf: settings_buffer(&device, "roll_off_mode", 16),
            ui_uniform_buf: settings_buffer(&device, "roll_off_ui_params", 48),
            bind_groups: Vec::with_capacity(4),
            ui_bind_groups: Vec::with_capacity(4),
        });
    if let Some(drawn) = &drawn {
        drawn.capture(&mut ctx);
    }
    let post = target.post_process_write();
    let bindings = if let Some(drawn) = &drawn {
        let mut words = [0u32; 12];
        words[..4].copy_from_slice(&tonemap);
        words[4..].copy_from_slice(&drawn.composite.settings(0.0).map(f32::to_bits));
        write_words(&queue, &entry.ui_uniform_buf, &words);
        cached_bind_group(
            &mut entry.ui_bind_groups,
            drawn.key(post.source.id()),
            || {
                device.create_bind_group(
                    label,
                    &cache.get_bind_group_layout(&pipeline.ui_layout),
                    &BindGroupEntries::sequential((
                        post.source,
                        &drawn.screens.texture_view,
                        &drawn.previous.texture_view,
                        &pipeline.sampler,
                        entry.ui_uniform_buf.as_entire_binding(),
                        marks.buffer().as_entire_binding(),
                    )),
                )
            },
        )
    } else {
        write_words(&queue, &entry.uniform_buf, &tonemap);
        cached_bind_group(&mut entry.bind_groups, post.source.id(), || {
            device.create_bind_group(
                label,
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((
                    post.source,
                    &pipeline.sampler,
                    entry.uniform_buf.as_entire_binding(),
                    marks.buffer().as_entire_binding(),
                )),
            )
        })
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), label);
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    marks.wipe(ctx.command_encoder());
    time_span.end(ctx.command_encoder());
}

/// Whether the tonemap pass may draw the screens itself. It may when no other
/// pass runs between it and the composite (`merge_allowed`) and no
/// sharpening runs after it. When sharpening runs, the sharpening pass draws
/// the screens instead.
fn tonemap_draws_screens(merge_allowed: bool, sharpen_active: bool) -> bool {
    merge_allowed && !sharpen_active
}

/// Checks that the screens are drawn by exactly one of the three passes
/// (the tonemap, the sharpening, the composite's own), or by none when
/// drawing them would change nothing. It tries each kind of composite, with
/// sharpening on and off, and with merging allowed and not.
#[cfg(feature = "probes")]
fn screens_drawn_once() -> Result<String, String> {
    use crate::ui_composite::UiComposite;
    let plain = UiComposite::new(Handle::default(), Handle::default());
    let held = UiComposite {
        held: true,
        ..plain.clone()
    };
    let bare = UiComposite {
        bare: true,
        ..plain.clone()
    };
    let bare_brightened = UiComposite {
        gamma: 1.2,
        ..bare.clone()
    };
    let transition = UiComposite {
        progress: 0.5,
        ..plain.clone()
    };
    // Each composite, and how many passes should draw it: held screens and
    // left-out screens at a gamma of 1 are drawn by none.
    let cases = [
        ("no composite", None, 0),
        ("plain", Some(&plain), 1),
        ("held", Some(&held), 0),
        ("bare", Some(&bare), 0),
        ("bare and brightened", Some(&bare_brightened), 1),
        ("transition", Some(&transition), 1),
    ];
    let mut failures = Vec::new();
    for (name, ui, wanted) in cases {
        for allowed in [false, true] {
            for sharpen_active in [false, true] {
                let tonemap = merge_choice(tonemap_draws_screens(allowed, sharpen_active), ui);
                // The sharpening pass runs only when sharpening is active.
                let sharpen = if sharpen_active {
                    merge_choice(allowed, ui)
                } else {
                    Merge::Separate
                };
                let merged = [tonemap, sharpen];
                let by_merge = merged.iter().filter(|c| **c == Merge::Draw).count();
                let skipped = merged.iter().any(|c| *c != Merge::Separate);
                // The composite's own pass skips a view an earlier pass
                // marked, and otherwise draws unless its screens are held or
                // change nothing.
                let by_own =
                    usize::from(!skipped && ui.is_some_and(|ui| !ui.held && !ui.changes_nothing()));
                let drawn = by_merge + by_own;
                if drawn != wanted {
                    failures.push(format!(
                        "{name} allowed={allowed} sharpen={sharpen_active}: drawn {drawn} times"
                    ));
                }
            }
        }
    }
    sim::probe::check(failures.is_empty(), format!("failures={failures:?}"))
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    const AGX_INSET_COLS: [[f32; 3]; 3] = [
        [0.842_479_05, 0.042_328_242, 0.042_375_654],
        [0.078_433_6, 0.878_468_63, 0.078_433_6],
        [0.079_223_745, 0.079_166_13, 0.879_143],
    ];

    const AGX_OUTSET_COLS: [[f32; 3]; 3] = [
        [1.196_879, -0.052_896_854, -0.052_971_635],
        [-0.098_020_88, 1.151_903_2, -0.098_043_45],
        [-0.099_029_74, -0.098_961_174, 1.151_073_7],
    ];

    fn mul_mat3_cols(cols: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
        [
            cols[0][0] * v[0] + cols[1][0] * v[1] + cols[2][0] * v[2],
            cols[0][1] * v[0] + cols[1][1] * v[1] + cols[2][1] * v[2],
            cols[0][2] * v[0] + cols[1][2] * v[1] + cols[2][2] * v[2],
        ]
    }

    fn encode_srgb(c: f32) -> f32 {
        let v = c.max(0.0);
        if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    }

    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn encode_22(c: f32) -> f32 {
        c.max(0.0).powf(1.0 / 2.2)
    }

    fn agx_ref(rgb: [f32; 3], punchy: bool) -> [f32; 3] {
        let lin = rgb.map(|c| c.max(0.0));
        let peak = lin[0].max(lin[1].max(lin[2]));
        let inset_w = 0.10 + 0.68 * smoothstep(1.5, 6.5, peak);
        let inset_v = mul_mat3_cols(AGX_INSET_COLS, lin);
        let v = [0, 1, 2].map(|i| lin[i] + (inset_v[i] - lin[i]) * inset_w);
        let mut mapped =
            v.map(|x| ((x * (2.38 * x + 0.095)) / (x * (2.34 * x + 0.63) + 0.155)).clamp(0.0, 1.0));
        let outset_w = inset_w * (1.0 - 0.55 * smoothstep(1.6, 6.5, peak));
        let outset_v = mul_mat3_cols(AGX_OUTSET_COLS, mapped);
        mapped =
            [0, 1, 2].map(|i| (mapped[i] + (outset_v[i] - mapped[i]) * outset_w).clamp(0.0, 1.0));
        let mut out = mapped.map(encode_22);
        let luma = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
        let contrast_k = if punchy { 0.46 } else { 0.28 } * smoothstep(0.08, 0.26, luma);
        for c in &mut out {
            let hermite = *c * *c * (3.0 - 2.0 * *c);
            *c = (*c + (hermite - *c) * contrast_k).clamp(0.0, 1.0);
        }
        let luma2 = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
        let sat_boost = if punchy { 1.18 } else { 1.07 };
        let sat_mask = smoothstep(0.06, 0.24, luma2) * (1.0 - 0.60 * smoothstep(0.84, 0.99, luma2));
        let sat = 1.0 + (sat_boost - 1.0) * sat_mask;
        out.map(|c| (luma2 + (c - luma2) * sat).clamp(0.0, 1.0))
    }

    fn aces_ref(rgb: [f32; 3]) -> [f32; 3] {
        let lin = rgb.map(|c| c.max(0.0));
        let luma_in = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
        let blend = smoothstep(0.001, 0.055, luma_in);
        lin.map(|x| {
            let mapped = ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0);
            let encoded = encode_srgb(mapped);
            let toe = encode_22(x) * 0.90;
            (toe + (encoded - toe) * blend).clamp(0.0, 1.0)
        })
    }

    let modes_ok = tonemap_mode_from(None) == 0
        && tonemap_mode_from(Some("agx")) == 0
        && tonemap_mode_from(Some(" agx_punchy ")) == 1
        && tonemap_mode_from(Some("punchy")) == 1
        && tonemap_mode_from(Some("aces")) == 2
        && tonemap_mode_from(Some("rolloff")) == 3
        && tonemap_mode_from(Some("off")) == 4
        && tonemap_mode_from(Some("original")) == 4
        && tonemap_mode_from(Some("none")) == 4
        && tonemap_mode_from(Some("unknown")) == 0;

    fn roll_off_ref(v: f32) -> f32 {
        let knee = 0.9_f32;
        let room = 1.0 - knee;
        let over = (v - knee).max(0.0);
        v.min(knee) + room * (1.0 - (-over / room).exp())
    }
    let off_identity_ok = [0.0_f32, 0.25, 0.5, 0.75, 1.0].into_iter().all(|srgb| {
        let lin = srgb.powf(2.2);
        (encode_22(lin).clamp(0.0, 1.0) - srgb).abs() < 1e-5
    });
    let rolloff_ok = [0.0_f32, 0.45, 0.9].into_iter().all(|srgb| {
        let lin = srgb.powf(2.2);
        (roll_off_ref(encode_22(lin)) - srgb).abs() < 1e-5
    }) && {
        let hi = roll_off_ref(encode_22(4.0));
        hi > 0.9 && hi < 1.0
    };

    let roundtrip_ok = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .into_iter()
        .all(|basis| {
            let back = mul_mat3_cols(AGX_OUTSET_COLS, mul_mat3_cols(AGX_INSET_COLS, basis));
            (0..3).all(|i| (back[i] - basis[i]).abs() < 1e-3)
        });

    let levels = [
        0.0_f32, 0.0005, 0.0014, 0.003, 0.0063, 0.015, 0.03, 0.05, 0.08, 0.12, 0.18, 0.5, 1.0, 4.0,
        16.0,
    ];
    let agx_ok = [false, true].into_iter().all(|punchy| {
        let mut prev = -1.0_f32;
        levels.into_iter().all(|l| {
            let mapped = agx_ref([l, l, l], punchy);
            let valid = mapped.into_iter().all(|c| (0.0..=1.0).contains(&c)) && mapped[0] > prev;
            prev = mapped[0];
            valid
        })
    });
    let mut prev = -1.0_f32;
    let aces_ok = levels.into_iter().all(|l| {
        let mapped = aces_ref([l, l, l]);
        let valid = mapped.into_iter().all(|c| (0.0..=1.0).contains(&c)) && mapped[0] > prev;
        prev = mapped[0];
        valid
    });
    let dark_toe_ok = [0.05_f32, 0.10_f32].into_iter().all(|srgb| {
        let lin = srgb.powf(2.2);
        let floor = if srgb < 0.08 { 0.040 } else { 0.082 };
        agx_ref([lin; 3], false)[0] >= floor
            && agx_ref([lin; 3], true)[0] >= floor
            && aces_ref([lin; 3])[0] >= floor
    });

    let highlight_ok = agx_ref([1.0; 3], false)[0] >= 0.88
        && agx_ref([1.0; 3], true)[0] >= 0.88
        && agx_ref([4.0; 3], false)[0] > agx_ref([1.0; 3], false)[0];

    let hsv_sat = |c: [f32; 3]| {
        let mx = c[0].max(c[1].max(c[2]));
        let mn = c[0].min(c[1].min(c[2]));
        if mx > 1e-4 { (mx - mn) / mx } else { 0.0 }
    };
    let purple_std = agx_ref([0.80, 0.06, 1.20], false);
    let purple_pnch = agx_ref([0.80, 0.06, 1.20], true);
    let core_std = agx_ref([3.50, 1.20, 5.00], false);
    let saber_sat_ok =
        hsv_sat(purple_std) >= 0.65 && hsv_sat(purple_pnch) >= 0.65 && hsv_sat(core_std) < 0.12;

    let rt_direct_ok = rt_direct_active_for(
        LightingMode::Baked,
        false,
        true,
        crate::render_options::RtDirectMode::Auto,
    ) && !rt_direct_active_for(
        LightingMode::Baked,
        true,
        true,
        crate::render_options::RtDirectMode::Auto,
    ) && !rt_direct_active_for(
        LightingMode::Enhanced,
        false,
        true,
        crate::render_options::RtDirectMode::Auto,
    ) && !rt_direct_active_for(
        LightingMode::Classic,
        false,
        true,
        crate::render_options::RtDirectMode::Auto,
    ) && rt_direct_active_for(
        LightingMode::Enhanced,
        false,
        true,
        crate::render_options::RtDirectMode::All,
    ) && !rt_direct_active_for(
        LightingMode::Baked,
        false,
        false,
        crate::render_options::RtDirectMode::All,
    );

    vec![
        (
            "tonemap_mode_parses_env_names",
            check(modes_ok, format!("modes_ok={modes_ok}")),
        ),
        (
            "agx_inset_outset_roundtrips_unit_vectors",
            check(roundtrip_ok, format!("roundtrip_ok={roundtrip_ok}")),
        ),
        (
            "tonemappers_are_bounded_and_monotonic_on_luminance_ramp",
            check(
                agx_ok && aces_ok && dark_toe_ok,
                format!("agx_ok={agx_ok} aces_ok={aces_ok} dark_toe_ok={dark_toe_ok}"),
            ),
        ),
        (
            "agx_preserves_crisp_highlight_headroom",
            check(highlight_ok, format!("highlight_ok={highlight_ok}")),
        ),
        (
            "agx_preserves_vivid_saber_saturation",
            check(saber_sat_ok, format!("saber_sat_ok={saber_sat_ok}")),
        ),
        (
            "original_and_rolloff_curves_match_classic_range",
            check(
                off_identity_ok && rolloff_ok,
                format!("off_identity_ok={off_identity_ok} rolloff_ok={rolloff_ok}"),
            ),
        ),
        (
            "rt_direct_auto_requires_baked_lighting_mode",
            check(rt_direct_ok, format!("rt_direct_ok={rt_direct_ok}")),
        ),
        ("screens_drawn_by_exactly_one_pass", screens_drawn_once()),
    ]
}
