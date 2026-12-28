//! Anti-aliasing as the options choose it (`display.msaa`, `Antialias`):
//! multisampling (1, 2 or 4 samples), Bevy's temporal anti-aliasing, or an
//! upscaler (`Upscaler`). The upscaler is NVIDIA's DLSS (the `dlss`
//! feature: Vulkan on Windows and Linux, an RTX card), or kjk's own
//! temporal upscaler (`upscale`), which works on every card, or AMD's FSR 3.1
//! (`fsr_pass`, the `fsr` feature). DLSS and FSR draw at the window's size
//! (DLAA, FSR Native) or at a smaller size. kjk's own upscaler draws at a
//! smaller size only. All three offer the same four smaller sizes (`Scale`).
//!
//! A temporal choice jitters the scene camera's projection each frame and
//! resolves the frames together through the motion vectors of the depth
//! and motion prepass (`MotionVectorPrepass`): every surface that writes
//! depth writes its motion there too (`material`, `motion_proxy`), and what
//! does not (glows, particles, blended sheets) moves with what is behind it.
//!
//! A temporal choice declares the full depth prepass and the motion
//! prepass it reads. The `prepasses` module then gives them to the scene
//! camera. Under multisampling, nothing reads a prepass. There, the GPU load
//! check (`prepasses::LoadCheck`) asks for the full depth prepass while the
//! GPU is close to holding the frame rate back, or while it cannot time
//! the GPU.
//!
//! Every camera drawing onto the world's target (the scene's, the overlays
//! that draw the HUD, the screens, the fade, a movie) takes the same
//! samples and texture, as they share the world's main texture only while
//! they agree; the jitter, the prepass and the resolve are the scene
//! camera's alone, so the overlays draw crisp at the window's size after
//! the resolve (and after DLSS's upscale).
//!
//! The texture is a float one (`Hdr`) under DLSS and FSR, which ask for it, and
//! under the options' Enhanced lighting (`rolloff`), under every choice of
//! anti-aliasing. Otherwise it is an 8-bit one.
//!
//! The history the resolve keeps is dropped (`reset`) on a cut: the camera
//! jumping (a dialogue's shots, an area entered, a teleport: `CUT_METRES`
//! more than its speed allows, or `CUT_DEGREES`, in one frame, or a change
//! of field of view) or coming back
//! from not drawing (a movie, a loading screen), and whenever a view says so
//! (`TemporalCut`). It stays when only the origin moves from which the drawn places
//! count (`keep_history`).
//!
//! `KJK_AA` overrides the setting for a run (`taa`, `taa_performance`,
//! `dlss_quality`, …);
//! `KJK_MOTION_DEBUG=1` draws the motion vectors over the scene instead
//! (`motion_debug.wesl`: grey still, red right, green down, 16 pixels a
//! frame at the extremes; magenta where the camera has no prepass).

use crate::shader_checks::load_internal_asset;
use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::asset::uuid_handle;
use bevy::camera::CameraMainTextureUsages;
use bevy::camera::Hdr;
use bevy::camera::RenderTarget;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::core_pipeline::prepass::{
    BackgroundMotionVectorsBindGroup, BackgroundMotionVectorsPipelineId, MotionVectorPrepass,
    PreviousViewData,
};
use bevy::math::Vec3A;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey, PreviousGlobalTransform};
use bevy::prelude::*;
use bevy::render::camera::{MipBias, TemporalJitter};
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError, TextureUsages,
};
use bevy::shader::ShaderRef;

use crate::display::Display;
use crate::fsr_pass::{Fsr, FsrNow, FsrStarting, FsrStatus};
use crate::lifecycle_view::OverlayCamera;
use crate::prepasses::{DerivedPrepasses, Need, PrepassNeeds};
use crate::scene::RenderOrigin;
use crate::sharpen::Sharpen;
use crate::upscale::Upscale;

const DEBUG_SHADER: Handle<Shader> = uuid_handle!("3c1d7e92-5a40-4f6b-9e21-8d0b6f4a2c75");

/// A camera moving farther than this in one frame cut (metres), over
/// `CUT_STEPS` times what it moved the frame before. A swoop at speed moves
/// farther than this every frame, and that is motion, not a cut.
pub const CUT_METRES: f32 = 2.0;
const CUT_STEPS: f32 = 2.0;
/// Or turning farther (degrees).
pub const CUT_DEGREES: f32 = 30.0;
/// Or its field of view changing by more (degrees): a zoom eased over
/// frames is motion, a shot's new lens is a cut.
pub const CUT_FOV_DEGREES: f32 = 2.0;

/// Opt-in resource keeping `Hdr` (`Rgba16Float`) attached to scene cameras even
/// under `LightingMode::Classic`. Used by `kjk-studio` so `bevy_egui` (whose
/// pipeline targets `Rgba8UnormSrgb`, not Classic's `Rgba8Unorm` main texture)
/// can draw overlays cleanly when switching between Enhanced and Classic lighting.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct ForceHdrTarget(pub bool);

/// The frame an upscaler draws, as a share of the window's side, before it
/// upscales. These are NVIDIA's ratios for DLSS's quality modes, and kjk's
/// own upscaler offers the same sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// The window's size: anti-aliasing alone (DLAA).
    Full,
    /// Two thirds.
    Quality,
    /// 58 %.
    Balanced,
    /// A half.
    Performance,
    /// A third.
    UltraPerformance,
}

impl Scale {
    /// The side of the frame it draws, as a share of the window's.
    pub fn share(self) -> f32 {
        match self {
            Scale::Full => 1.0,
            Scale::Quality => 2.0 / 3.0,
            Scale::Balanced => 0.58,
            Scale::Performance => 0.5,
            Scale::UltraPerformance => 1.0 / 3.0,
        }
    }

    /// The mip bias NVIDIA asks of a frame drawn at that share, so its
    /// textures are as sharp as the frame shown: log2 of the share, less 1.
    /// The 1 is the bias Bevy's TAA gives a frame at the window's size.
    pub(crate) fn mip_bias(self) -> MipBias {
        MipBias(self.share().log2() - 1.0)
    }
}

/// What draws a smaller frame and shows it at the window's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upscaler {
    /// NVIDIA's DLSS, on an RTX card with a build that has it.
    Dlss,
    /// kjk's own temporal resolve (`upscale`), on every card.
    Taa,
    /// AMD's FSR 3.1 upscaler (`fsr_pass`), in a build with the `fsr`
    /// feature.
    Fsr,
}

/// How the scene is anti-aliased.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Antialias {
    /// Multisampling at 1 (none), 2 or 4 samples.
    Msaa(u32),
    /// Bevy's temporal anti-aliasing at the window's size.
    Taa,
    /// An upscaler drawing at a share of the window's side.
    Upscale(Upscaler, Scale),
}

/// Each choice and its setting's value, in the options' order
/// (`ui::antialias::VALUES`). kjk's own upscaler is not offered at the
/// window's size, since that is TAA.
pub fn choices() -> impl Iterator<Item = (Antialias, &'static str)> {
    ui::antialias::VALUES
        .into_iter()
        .map(|value| (Antialias::named(value), value))
}

impl Antialias {
    /// The choice a setting names: 4 samples when it names none
    /// (`ui::antialias::normal`).
    pub fn named(name: &str) -> Antialias {
        use ui::antialias::{DLAA, DLSS, FSR, MSAA_2X, MSAA_4X, OFF, TAA};
        let scale = |tier: usize| match tier {
            1 => Scale::Quality,
            2 => Scale::Balanced,
            3 => Scale::Performance,
            4 => Scale::UltraPerformance,
            _ => Scale::Full,
        };
        match ui::antialias::split(name) {
            (OFF, _) => Antialias::Msaa(1),
            (MSAA_2X, _) => Antialias::Msaa(2),
            (MSAA_4X, _) => Antialias::Msaa(4),
            (TAA, 0) => Antialias::Taa,
            (TAA, tier) => Antialias::Upscale(Upscaler::Taa, scale(tier)),
            (FSR, tier) => Antialias::Upscale(Upscaler::Fsr, scale(tier)),
            (DLAA, _) => Antialias::Upscale(Upscaler::Dlss, Scale::Full),
            (DLSS, tier) => Antialias::Upscale(Upscaler::Dlss, scale(tier)),
            _ => Antialias::Msaa(4),
        }
    }

    pub fn name(self) -> &'static str {
        ui::antialias::VALUES
            .into_iter()
            .find(|value| Antialias::named(value) == self)
            .unwrap_or("4")
    }

    /// Whether it resolves frames together (jitter, motion vectors).
    pub fn temporal(self) -> bool {
        !matches!(self, Antialias::Msaa(_))
    }

    /// The samples a pixel of a screen's 3D view takes (`gui_scene`: the
    /// main menu, the character sheet). A view draws into an image of its
    /// own, with no TAA or DLSS, so under those it takes 4.
    pub fn view_msaa(self) -> Msaa {
        if self.temporal() {
            Msaa::Sample4
        } else {
            self.msaa()
        }
    }

    /// The samples a pixel of the world's target takes.
    pub(crate) fn msaa(self) -> Msaa {
        match self {
            Antialias::Msaa(1) | Antialias::Taa | Antialias::Upscale(..) => Msaa::Off,
            Antialias::Msaa(2) => Msaa::Sample2,
            Antialias::Msaa(_) => Msaa::Sample4,
        }
    }
}

/// The choice this run makes: `KJK_AA`'s, else the setting's.
pub fn chosen(display: &Display) -> Antialias {
    crate::live_env::var("KJK_AA").map_or(display.antialias, |name| Antialias::named(&name))
}

/// The choices this machine offers: DLSS's where its card and build have it,
/// and FSR's in a build with the `fsr` feature.
pub fn offered(dlss: bool) -> Vec<String> {
    choices()
        .filter(|(choice, _)| match choice {
            Antialias::Upscale(Upscaler::Dlss, _) => dlss,
            Antialias::Upscale(Upscaler::Fsr, _) => cfg!(feature = "fsr"),
            _ => true,
        })
        .map(|(_, value)| value.to_string())
        .collect()
}

/// A view saying the scene camera cut (a shot it framed anew, an area
/// entered), so the resolve forgets the frames before: set it for the frame.
#[derive(Resource, Default)]
pub struct TemporalCut(pub bool);

/// What the scene camera was last frame: where, how far it had moved in
/// that frame (metres), facing, its field of view, whether it drew (`cut`).
#[derive(Component, Clone, Copy)]
struct LastPose {
    at: Vec3,
    step: f32,
    facing: Quat,
    fov: f32,
    drew: bool,
}

/// What the machine offers and the run uses (`dump`'s `antialias`).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Temporal {
    /// The choice the run asked for.
    pub asked: Antialias,
    /// What it uses. DLAA asked of a card or build without DLSS is TAA.
    /// A smaller DLSS frame is kjk's own upscaler at the same size.
    pub used: Antialias,
    /// The card and the build have DLSS.
    pub dlss: bool,
    /// FSR at this size was asked for, and its context is being made. The
    /// camera draws with `used` until then (`FsrStarting`).
    pub fsr_starting: Option<Scale>,
}

impl Default for Temporal {
    fn default() -> Temporal {
        Temporal {
            asked: Antialias::Msaa(4),
            used: Antialias::Msaa(4),
            dlss: false,
            fsr_starting: None,
        }
    }
}

/// The cameras taking the choice's samples and texture (`apply`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Applied;

pub struct TemporalPlugin;

impl Plugin for TemporalPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            DEBUG_SHADER,
            "motion_debug.wesl",
            crate::shader_checks::wesl
        );
        app.add_plugins((
            MaterialPlugin::<MotionDebugMaterial>::default(),
            crate::upscale::UpscalePlugin,
            crate::sharpen::SharpenPlugin,
        ))
        .init_resource::<Temporal>()
        .init_resource::<TemporalCut>()
        .add_systems(PreStartup, choose)
        .add_systems(
            Last,
            (
                choose,
                apply
                    .in_set(Applied)
                    .in_set(crate::prepasses::DeclarePrepassNeeds),
                ApplyDeferred.in_set(Applied),
                keep_history,
                cut,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            motion_debug.before(bevy::transform::TransformSystems::Propagate),
        );
        if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render_app.add_systems(
                bevy::render::Render,
                forget_background_motion.in_set(bevy::render::RenderSystems::Prepare),
            );
        }
        // After Bevy's DLSS has set the frame to draw, which it does before
        // the view targets are made.
        #[cfg(dlss)]
        if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render_app.add_systems(
                bevy::render::Render,
                drawn_size
                    .in_set(bevy::render::RenderSystems::PrepareViews)
                    .after(bevy::render::view::prepare_view_targets),
            );
        }
    }
}

/// Takes Bevy's background motion pass off a camera that no longer draws
/// motion. Bevy gives a camera with a motion prepass a pipeline and a bind
/// group for that pass, and never takes them back. The scene camera keeps
/// its depth prepass when it leaves TAA or DLSS for another choice. Its
/// prepass then still ran the kept pipeline, which writes motion, into a
/// pass with no motion texture. The GPU refused that, and the game quit.
#[allow(clippy::type_complexity)]
fn forget_background_motion(
    views: Query<
        Entity,
        (
            Without<MotionVectorPrepass>,
            Or<(
                With<BackgroundMotionVectorsPipelineId>,
                With<BackgroundMotionVectorsBindGroup>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for view in &views {
        commands.entity(view).try_remove::<(
            BackgroundMotionVectorsPipelineId,
            BackgroundMotionVectorsBindGroup,
        )>();
    }
}

/// Sets the frame a DLSS camera draws to its mode's share of the window
/// (`Scale::share`), which is the frame NVIDIA recommends for the
/// mode. The DLSS pass (`dlss_pass`) first sets the frame NVIDIA's runtime
/// reports for the mode. NVIDIA rounds that frame its own way, so it may
/// not match kjk's own upscaler's frame to the pixel. kjk sets the size
/// itself, so both upscalers draw the same frame at the same setting.
/// Before `dlss_wgpu` 6.0.1, the DLSS pass set the smallest frame the
/// runtime accepts instead. That was half the window's side for Quality,
/// Balanced and Performance alike. The size is kept on the camera's render
/// side, and the passes and the upscale read it from there, so it is set
/// there.
#[cfg(dlss)]
fn drawn_size(
    mut views: Query<(
        &bevy::anti_alias::dlss::Dlss,
        &bevy::render::view::ExtractedView,
        &mut bevy::camera::MainPassResolutionOverride,
    )>,
) {
    use bevy::anti_alias::dlss::DlssPerfQualityMode as Mode;
    for (dlss, view, mut size) in &mut views {
        let scale = match dlss.perf_quality_mode {
            Mode::Dlaa => Scale::Full,
            Mode::Quality => Scale::Quality,
            Mode::Balanced => Scale::Balanced,
            Mode::Performance => Scale::Performance,
            Mode::UltraPerformance => Scale::UltraPerformance,
            // kjk never asks for it: Bevy's size stays.
            Mode::Auto => continue,
        };
        let drawn = crate::upscale::drawn(view.viewport.zw(), scale.share());
        if size.0 != drawn {
            size.0 = drawn;
        }
    }
}

/// Whether this card and build have DLSS's upscaling.
#[cfg(dlss)]
fn dlss_supported(world: &World) -> bool {
    world.contains_resource::<bevy::anti_alias::dlss::DlssSuperResolutionSupported>()
}

#[cfg(not(dlss))]
fn dlss_supported(_world: &World) -> bool {
    false
}

/// Whether DLSS failed at runtime (`dlss_pass::DlssStatus`).
#[cfg(dlss)]
fn dlss_failed(world: &World) -> bool {
    world
        .get_resource::<crate::dlss_pass::DlssStatus>()
        .is_some_and(crate::dlss_pass::DlssStatus::failed)
}

#[cfg(not(dlss))]
fn dlss_failed(_world: &World) -> bool {
    false
}

/// Retries a previously failed DLSS context when the player switches back to it
/// or returns to the main menu.
#[cfg(dlss)]
pub(crate) fn retry_dlss(world: &World) {
    if let Some(status) = world.get_resource::<crate::dlss_pass::DlssStatus>() {
        status.retry();
    }
}

#[cfg(not(dlss))]
pub(crate) fn retry_dlss(_world: &World) {}

/// The project id NVIDIA's runtime asks of every application (any fixed
/// UUID; this one is kjk's). Inserted before Bevy's plugins (`runtime`).
#[cfg(dlss)]
pub fn dlss_project_id() -> bevy::anti_alias::dlss::DlssProjectId {
    bevy::anti_alias::dlss::DlssProjectId(bevy::asset::uuid::Uuid::from_u128(
        0x6b1f_3c2e_9d84_4a17_b5e0_2f7c_8a91_d463,
    ))
}

/// What the run uses, from what it asks and the machine has.
fn choose(world: &mut World) {
    // A run without the options (a viewer) has the defaults.
    let asked = chosen(
        &world
            .get_resource::<Display>()
            .cloned()
            .unwrap_or_else(Display::default),
    );
    let before = world.resource::<Temporal>().asked;
    if is_dlss(asked) && !is_dlss(before) {
        retry_dlss(world);
    }
    let dlss_bad = dlss_failed(world);
    let dlss = dlss_supported(world);
    let dlss_ok = dlss && !dlss_bad;
    // A build without FSR has no status, and it treats FSR as failed.
    let status = world
        .get_resource::<FsrStatus>()
        .filter(|_| cfg!(feature = "fsr"))
        .cloned();
    if let Some(status) = &status
        && is_fsr(asked)
        && !is_fsr(before)
    {
        status.retry();
    }
    let fsr = status.as_ref().map_or(FsrNow::Failed, FsrStatus::now);
    let (used, fsr_starting) = match asked {
        Antialias::Upscale(Upscaler::Dlss, scale) if !dlss_ok => (own_upscaler(scale), None),
        Antialias::Upscale(Upscaler::Fsr, scale) => match fsr {
            FsrNow::Ready => (asked, None),
            FsrNow::Starting => (own_upscaler(scale), Some(scale)),
            FsrNow::Failed => (own_upscaler(scale), None),
        },
        other => (other, None),
    };
    let now = Temporal {
        asked,
        used,
        dlss,
        fsr_starting,
    };
    let mut temporal = world.resource_mut::<Temporal>();
    if *temporal != now {
        // In a build with FSR, FSR that is starting is not missing, and a
        // failed FSR or DLSS logs its own warning (`fsr_pass`, `dlss_pass`).
        let missing =
            asked != used && !(is_fsr(asked) && status.is_some()) && !(is_dlss(asked) && dlss_bad);
        if missing {
            warn!(target: "display", ?asked, ?used, "the upscaler asked for is not available here, so TAA draws instead");
        }
        info!(target: "display", ?used, "anti-aliasing");
        *temporal = now;
    }
}

/// Whether the choice is DLSS's.
fn is_dlss(choice: Antialias) -> bool {
    matches!(choice, Antialias::Upscale(Upscaler::Dlss, _))
}

/// Whether the choice is FSR's.
fn is_fsr(choice: Antialias) -> bool {
    matches!(choice, Antialias::Upscale(Upscaler::Fsr, _))
}

/// What draws in place of an upscaler the run cannot use: kjk's own
/// upscaler at the same size, or TAA at the window's size.
pub fn own_upscaler(scale: Scale) -> Antialias {
    match scale {
        Scale::Full => Antialias::Taa,
        scale => Antialias::Upscale(Upscaler::Taa, scale),
    }
}

/// Whether a camera draws onto the world's target: the window's, or the
/// headless frame's image.
fn on_world_target(
    target: Option<&RenderTarget>,
    capture: Option<&console::CaptureTarget>,
) -> bool {
    match target {
        None | Some(RenderTarget::Window(_)) => true,
        Some(RenderTarget::Image(image)) => matches!(
            capture,
            Some(console::CaptureTarget::Image(handle)) if handle.id() == image.handle.id()
        ),
        Some(_) => false,
    }
}

/// Every camera on the world's target takes the samples and texture of the
/// choice. The scene camera also takes its jitter, its resolve and, under a
/// temporal choice, its sharpening (`sharpen`). A temporal choice declares
/// the prepasses it reads.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn apply(
    temporal: Res<Temporal>,
    display: Option<Res<Display>>,
    mut needs: ResMut<PrepassNeeds>,
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    force_hdr: Option<Res<ForceHdrTarget>>,
    capture: Option<Res<console::CaptureTarget>>,
    mut cameras: Query<(
        Entity,
        &mut Msaa,
        Option<&RenderTarget>,
        Has<Camera3d>,
        Has<OverlayCamera>,
        Has<Hdr>,
        Has<TemporalAntiAliasing>,
        Option<&DlssOn>,
        &mut CameraMainTextureUsages,
        Has<TemporalJitter>,
        Option<&Upscale>,
        Option<&Fsr>,
        Option<&FsrStarting>,
        Option<&Sharpen>,
    )>,
    mut commands: Commands,
) {
    let used = temporal.used;
    // A run without the options (a viewer) has the default strength.
    let sharpen = crate::sharpen::wanted(used, display.as_deref().unwrap_or(&Display::default()));
    let reader = match used {
        Antialias::Msaa(_) => None,
        Antialias::Taa => Some("TAA"),
        Antialias::Upscale(Upscaler::Taa, _) => Some("kjk's upscaler"),
        Antialias::Upscale(Upscaler::Dlss, Scale::Full) => Some("DLAA"),
        Antialias::Upscale(Upscaler::Dlss, _) => Some("DLSS"),
        Antialias::Upscale(Upscaler::Fsr, _) => Some("FSR"),
    };
    if let Some(reader) = reader {
        needs.declare(reader, Need::TEMPORAL);
    }
    let dlss = matches!(used, Antialias::Upscale(Upscaler::Dlss, _));
    // While FSR starts, the camera keeps FSR's texture, so nothing changes
    // but the resolve once FSR is ready.
    let fsr = is_fsr(used) || temporal.fsr_starting.is_some();
    // A run without the options (a viewer) has Classic lighting.
    let hdr = dlss
        || fsr
        || lighting.is_some_and(|lighting| lighting.enhanced())
        || force_hdr.is_some_and(|f| f.0);
    // Leaving DLSS takes two frames. Bevy clears its DLSS state from a
    // camera's render side (NVIDIA's feature and the smaller rectangle the
    // scene is drawn in) only while the camera is still HDR. If HDR went in
    // the same frame as DLSS, that state would stay. A 4x frame would then
    // be drawn in the smaller rectangle, and a TAA frame would be black. So
    // this frame only DLSS goes, and the next frame the cameras take the
    // new choice.
    if !dlss {
        let mut leaving = false;
        for (entity, .., dlss_on, _, _, _, _, _, _) in &cameras {
            if dlss_on.is_some() {
                remove_dlss(&mut commands.entity(entity));
                leaving = true;
            }
        }
        if leaving {
            return;
        }
    }
    // Bevy's DLSS adds the storage usage to the scene camera's main
    // texture, since NVIDIA's upscaler writes its frame there. Bevy shares
    // a main texture only between cameras that ask for the same usages.
    // Without the storage usage, the HUD's camera gets an empty texture of
    // its own, and its frame replaces the world with black. So every
    // camera on the world's target asks for the same usages as the scene
    // camera while DLSS is on. FSR writes its frame there in the same way.
    let usages = if dlss || fsr {
        CameraMainTextureUsages::default().with(TextureUsages::STORAGE_BINDING)
    } else {
        CameraMainTextureUsages::default()
    };
    for (
        entity,
        mut msaa,
        target,
        is_3d,
        overlay,
        has_hdr,
        has_taa,
        dlss_on,
        mut main_usages,
        has_jitter,
        upscale,
        fsr_on,
        starting,
        sharpened,
    ) in &mut cameras
    {
        if !on_world_target(target, capture.as_deref()) {
            continue;
        }
        if *msaa != used.msaa() {
            *msaa = used.msaa();
        }
        if main_usages.0 != usages.0 {
            main_usages.0 = usages.0;
        }
        let mut camera = commands.entity(entity);
        // A safeguard in case a camera is gone by the time this is applied.
        // The menu's camera was, in the frame a session's scene camera took
        // its place (`scene_camera::replace_camera`), while sessions were
        // installed in `Last`. They are installed in
        // `session_flow::SessionTransition` now, before this system runs.
        if hdr != has_hdr {
            if hdr {
                camera.try_insert(Hdr);
            } else {
                camera.try_remove::<Hdr>();
            }
        }
        if !is_3d || overlay {
            continue;
        }
        let taa = used == Antialias::Taa;
        if taa && !has_taa {
            // DLSS's own bias, if it was DLSS, goes with it.
            camera.insert((TemporalAntiAliasing::default(), MipBias::default()));
        }
        if !taa && has_taa {
            camera.remove::<TemporalAntiAliasing>();
        }
        if let Antialias::Upscale(Upscaler::Dlss, scale) = used {
            // Only when it changes: a new `Dlss` makes NVIDIA's feature anew.
            if dlss_on != Some(&DlssOn(scale)) {
                insert_dlss(&mut camera, scale);
                // Bevy's DLSS sets its bias only in the frame it makes
                // NVIDIA's feature. Every frame after, the camera's own is
                // extracted over it. So the camera carries the bias itself.
                camera.insert(scale.mip_bias());
            }
        }
        // kjk's own upscaler: its size, jitter, motion prepass and bias,
        // all anew when the size changes.
        let own = match used {
            Antialias::Upscale(Upscaler::Taa, scale) => Some(scale),
            _ => None,
        };
        match (own, upscale) {
            (Some(scale), Some(upscale)) if upscale.scale == scale.share() => {}
            (Some(scale), _) => {
                camera.insert((
                    Upscale {
                        scale: scale.share(),
                        reset: true,
                    },
                    TemporalJitter::default(),
                    scale.mip_bias(),
                ));
            }
            (None, Some(_)) => {
                camera.remove::<Upscale>();
            }
            (None, None) => {}
        }
        // FSR: its size, jitter and bias, all anew when the size changes.
        let fsr_scale = match used {
            Antialias::Upscale(Upscaler::Fsr, scale) => Some(scale),
            _ => None,
        };
        match (fsr_scale, fsr_on) {
            (Some(scale), Some(fsr)) if fsr.scale == scale => {}
            (Some(scale), _) => {
                camera.insert((
                    Fsr { scale, reset: true },
                    TemporalJitter::default(),
                    scale.mip_bias(),
                ));
            }
            (None, Some(_)) => {
                camera.remove::<Fsr>();
            }
            (None, None) => {}
        }
        match (temporal.fsr_starting, starting) {
            (Some(scale), Some(had)) if had.0 == scale => {}
            (Some(scale), _) => {
                camera.insert(FsrStarting(scale));
            }
            (None, Some(_)) => {
                camera.remove::<FsrStarting>();
            }
            (None, None) => {}
        }
        match (sharpen, sharpened) {
            (Some(sharpen), Some(had)) if *had == sharpen => {}
            (Some(sharpen), _) => {
                camera.insert(sharpen);
            }
            (None, Some(_)) => {
                camera.remove::<Sharpen>();
            }
            (None, None) => {}
        }
        camera.insert_if_new(DerivedPrepasses);
        if !used.temporal() && has_jitter {
            camera.remove::<(TemporalJitter, MipBias)>();
        }
        if used.temporal() {
            camera.insert_if_new(LastPose {
                at: Vec3::ZERO,
                step: 0.0,
                facing: Quat::IDENTITY,
                fov: 0.0,
                drew: false,
            });
        }
    }
}

/// Attaches initial temporal, MSAA, HDR, and sharpening components to a newly
/// spawned 3D scene camera so render frame 1 already uses its final pipeline key.
/// Returns `(msaa, hdr)`.
pub(crate) fn apply_initial_to_camera(
    camera: &mut EntityCommands,
    temporal: &Temporal,
    display: Option<&Display>,
    lighting: Option<&crate::rolloff::LightingMode>,
) -> (Msaa, bool) {
    let used = temporal.used;
    let dlss = matches!(used, Antialias::Upscale(Upscaler::Dlss, _));
    let fsr = is_fsr(used) || temporal.fsr_starting.is_some();
    let hdr = dlss || fsr || lighting.is_some_and(|lighting| lighting.enhanced());
    let msaa = used.msaa();
    let usages = if dlss || fsr {
        CameraMainTextureUsages::default().with(TextureUsages::STORAGE_BINDING)
    } else {
        CameraMainTextureUsages::default()
    };
    camera.insert((msaa, usages, DerivedPrepasses));
    if hdr {
        camera.insert(Hdr);
    }
    if used == Antialias::Taa {
        camera.insert((TemporalAntiAliasing::default(), MipBias::default()));
    }
    if let Antialias::Upscale(Upscaler::Dlss, scale) = used {
        insert_dlss(camera, scale);
        camera.insert(scale.mip_bias());
    }
    if let Antialias::Upscale(Upscaler::Taa, scale) = used {
        camera.insert((
            Upscale {
                scale: scale.share(),
                reset: true,
            },
            TemporalJitter::default(),
            scale.mip_bias(),
        ));
    }
    if let Antialias::Upscale(Upscaler::Fsr, scale) = used {
        camera.insert((
            Fsr { scale, reset: true },
            TemporalJitter::default(),
            scale.mip_bias(),
        ));
    }
    if let Some(scale) = temporal.fsr_starting {
        camera.insert(FsrStarting(scale));
    }
    if let Some(sharpen) = crate::sharpen::wanted(used, display.unwrap_or(&Display::default())) {
        camera.insert(sharpen);
    }
    if used.temporal() {
        camera.insert(LastPose {
            at: Vec3::ZERO,
            step: 0.0,
            facing: Quat::IDENTITY,
            fov: 0.0,
            drew: false,
        });
    }
    (msaa, hdr)
}

/// A scene camera DLSS draws for, at its size.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct DlssOn(Scale);

#[cfg(dlss)]
fn insert_dlss(camera: &mut EntityCommands, scale: Scale) {
    use bevy::anti_alias::dlss::{Dlss, DlssPerfQualityMode, DlssSuperResolutionFeature};
    let perf_quality_mode = match scale {
        Scale::Full => DlssPerfQualityMode::Dlaa,
        Scale::Quality => DlssPerfQualityMode::Quality,
        Scale::Balanced => DlssPerfQualityMode::Balanced,
        Scale::Performance => DlssPerfQualityMode::Performance,
        Scale::UltraPerformance => DlssPerfQualityMode::UltraPerformance,
    };
    camera.insert((
        Dlss::<DlssSuperResolutionFeature> {
            perf_quality_mode,
            ..default()
        },
        DlssOn(scale),
    ));
}

#[cfg(not(dlss))]
fn insert_dlss(camera: &mut EntityCommands, scale: Scale) {
    // Never reached: `choose` uses TAA where the build has no DLSS.
    camera.insert(DlssOn(scale));
}

#[cfg(dlss)]
fn remove_dlss(camera: &mut EntityCommands) {
    camera.remove::<(bevy::anti_alias::dlss::Dlss, DlssOn)>();
    camera.remove::<bevy::camera::MainPassResolutionOverride>();
}

#[cfg(not(dlss))]
fn remove_dlss(camera: &mut EntityCommands) {
    camera.remove::<DlssOn>();
}

/// The epoch and the place of the render origin in the last frame.
type LastOrigin = Option<(u64, [i64; 3])>;

/// Whether something that is at `now` moved with the render origin, which moved by `shift`.
/// `before` is where it was in the last frame.
fn went_along(now: Vec3, before: Vec3, shift: Vec3) -> bool {
    now.distance_squared(before - shift) < now.distance_squared(before)
}

/// Keeps the resolve's history when the render origin moves (`RenderOrigin`). Nothing moves in
/// the picture then. So the places of the last frame, which the motion vectors start from, move
/// along with the origin. A body with a skeleton keeps no history in this one frame, because its
/// bones of the last frame are on the graphics card.
#[allow(clippy::type_complexity)]
fn keep_history(
    origin: Option<Res<RenderOrigin>>,
    mut last: Local<LastOrigin>,
    mut poses: Query<(&GlobalTransform, &mut LastPose)>,
    mut views: Query<(&GlobalTransform, &mut PreviousViewData)>,
    mut meshes: Query<(&GlobalTransform, &mut PreviousGlobalTransform)>,
) {
    let had = *last;
    *last = origin
        .as_ref()
        .map(|origin| (origin.epoch, origin.origin_mm));
    let (Some(origin), Some((epoch, at_mm))) = (origin, had) else {
        return;
    };
    if epoch != origin.epoch || at_mm == origin.origin_mm {
        return;
    }
    let shift = origin.delta_bevy_from(at_mm);
    for (now, mut pose) in &mut poses {
        if went_along(now.translation(), pose.at, shift) {
            pose.at -= shift;
        }
    }
    let (along, back) = (
        Mat4::from_translation(shift),
        Mat4::from_translation(-shift),
    );
    for (now, mut view) in &mut views {
        let before = view.view_from_world.inverse().w_axis.truncate();
        if went_along(now.translation(), before, shift) {
            view.view_from_world *= along;
            view.clip_from_world *= along;
            view.unjittered_clip_from_world *= along;
            view.world_from_clip = back * view.world_from_clip;
        }
    }
    for (now, mut mesh) in &mut meshes {
        if went_along(now.translation(), mesh.0.translation.into(), shift) {
            // Bevy takes the place of this frame for the next one only when it is newer than
            // the last change here.
            mesh.bypass_change_detection().0.translation -= Vec3A::from(shift);
        }
    }
}

/// Drops the resolve's history on a cut (`TemporalCut`, a jump, a lens
/// changed, the camera drawing again), and keeps this frame's pose.
#[allow(clippy::type_complexity)]
fn cut(
    mut asked: ResMut<TemporalCut>,
    mut cameras: Query<
        (
            &Camera,
            &GlobalTransform,
            &Projection,
            &mut LastPose,
            Option<&mut TemporalAntiAliasing>,
            Option<&mut Upscale>,
            Option<&mut Fsr>,
            Has<DlssOn>,
        ),
        Without<OverlayCamera>,
    >,
    #[cfg(dlss)] mut dlss: Query<&mut bevy::anti_alias::dlss::Dlss>,
) {
    let told = std::mem::take(&mut asked.0);
    for (camera, transform, projection, mut last, taa, upscale, fsr, has_dlss) in &mut cameras {
        let at = transform.translation();
        let facing = transform.rotation();
        let fov = match projection {
            Projection::Perspective(perspective) => perspective.fov.to_degrees(),
            _ => 0.0,
        };
        let step = at.distance(last.at);
        let jumped = step > CUT_METRES + CUT_STEPS * last.step
            || facing.angle_between(last.facing).to_degrees() > CUT_DEGREES
            || (fov - last.fov).abs() > CUT_FOV_DEGREES;
        let reset = told || jumped || !last.drew;
        *last = LastPose {
            at,
            // A cut's own jump is no speed to measure the next frame by.
            step: if reset { 0.0 } else { step },
            facing,
            fov,
            drew: camera.is_active,
        };
        if !reset {
            continue;
        }
        if let Some(mut taa) = taa {
            taa.reset = true;
        }
        if let Some(mut upscale) = upscale {
            upscale.reset = true;
        }
        if let Some(mut fsr) = fsr {
            fsr.reset = true;
        }
        #[cfg(dlss)]
        if has_dlss {
            for mut dlss in &mut dlss {
                dlss.reset = true;
            }
        }
        let _ = has_dlss;
    }
}

/// The motion vectors drawn over the scene (`KJK_MOTION_DEBUG`).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
pub struct MotionDebugMaterial {}

/// Drawn after every transparent surface (the sorted phase draws the least
/// first).
const LAST: f32 = 1.0e9;

impl Material for MotionDebugMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(DEBUG_SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(DEBUG_SHADER)
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn depth_bias(&self) -> f32 {
        LAST
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        if let Some(fragment) = descriptor.fragment.as_mut() {
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = None;
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

#[derive(Component)]
struct MotionDebugQuad;

/// The debug quad under the scene camera, while `KJK_MOTION_DEBUG` is set.
/// It reads the motion prepass, so it declares what TAA does.
fn motion_debug(
    cameras: Query<Entity, crate::lifecycle_view::SceneCamera>,
    mut needs: ResMut<PrepassNeeds>,
    quads: Query<(Entity, &ChildOf), With<MotionDebugQuad>>,
    mut materials: ResMut<Assets<MotionDebugMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut on: Local<Option<bool>>,
) {
    let on =
        *on.get_or_insert_with(|| std::env::var_os("KJK_MOTION_DEBUG").is_some_and(|v| v == "1"));
    if !on {
        return;
    }
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    needs.declare("the motion debug view", Need::TEMPORAL);
    let mut found = false;
    for (entity, parent) in &quads {
        if parent.parent() == camera {
            found = true;
        } else {
            commands.entity(entity).despawn();
        }
    }
    if !found {
        commands.entity(camera).with_child((
            Mesh3d(meshes.add(Rectangle::new(2.0, 2.0))),
            MeshMaterial3d(materials.add(MotionDebugMaterial {})),
            MotionDebugQuad,
            Transform::IDENTITY,
            Visibility::Inherited,
            NoFrustumCulling,
        ));
    }
}

/// The origin moves by 72 m, and everything that is drawn stays where it was for the camera. The
/// motion vectors begin at the same places as without the move, and the history stays. A model
/// that has its own place beside the area does not move with the origin.
#[cfg(feature = "probes")]
fn history_stays() -> Result<String, String> {
    use bevy::camera::CameraProjection;
    let mut world = World::new();
    world.init_resource::<RenderOrigin>();
    let lens = PerspectiveProjection {
        fov: 1.0,
        aspect_ratio: 1.5,
        ..default()
    };
    let proj = lens.get_clip_from_view();
    let (was, eye) = (
        Vec3::new(3_900.0, 20.0, -7.0),
        Vec3::new(3_902.0, 20.0, -7.0),
    );
    let view_from_world = Mat4::from_translation(-was);
    let clip_from_world = proj * view_from_world;
    let camera = world
        .spawn((
            GlobalTransform::from_translation(eye),
            LastPose {
                at: was,
                step: 2.0,
                facing: Quat::IDENTITY,
                fov: 0.0,
                drew: true,
            },
            PreviousViewData {
                view_from_world,
                clip_from_world,
                unjittered_clip_from_world: clip_from_world,
                clip_from_view: proj,
                world_from_clip: clip_from_world.inverse(),
                view_from_clip: proj.inverse(),
            },
        ))
        .id();
    let mut thing = |now: Vec3, before: Vec3| {
        let before = bevy::math::Affine3A::from_translation(before);
        let now = GlobalTransform::from_translation(now);
        world.spawn((now, PreviousGlobalTransform(before))).id()
    };
    let ship = thing(
        Vec3::new(3_950.0, 21.0, -90.0),
        Vec3::new(3_949.0, 21.0, -90.0),
    );
    let beside = thing(Vec3::ONE, Vec3::ZERO);
    let seen = |world: &World| -> Option<Vec3> {
        let view = world.get::<PreviousViewData>(camera)?;
        let ship = world.get::<PreviousGlobalTransform>(ship)?;
        Some(
            view.unjittered_clip_from_world
                .project_point3(ship.0.translation.into()),
        )
    };
    let follow = world.register_system(keep_history);
    let run = |world: &mut World| world.run_system(follow).map_err(|error| error.to_string());
    run(&mut world)?;
    let before = seen(&world).ok_or("the camera has no last frame")?;
    let mut origin = world.resource_mut::<RenderOrigin>();
    let shift = (origin.rebase_by_mm([72_000, 0, 0])).ok_or("the origin does not move")?;
    for moved in [camera, ship] {
        let now = world.get::<GlobalTransform>(moved).copied();
        let now = now.ok_or("something is gone")?.translation() - shift;
        world
            .entity_mut(moved)
            .insert(GlobalTransform::from_translation(now));
    }
    run(&mut world)?;
    let after = seen(&world).ok_or("the camera has no last frame")?;
    // In pixels of a screen that is 1,920 wide.
    let off = (after - before).truncate().length() * 960.0;
    let pose = world.get::<LastPose>(camera).ok_or("the camera is gone")?;
    let step = pose.at.distance(eye - shift);
    let stays = (world.get::<PreviousGlobalTransform>(beside))
        .is_some_and(|own| own.0.translation == Vec3A::ZERO);
    sim::probe::check(
        off < 0.05 && (step - 2.0).abs() < 0.01 && stays,
        format!(
            "after a move of {:.0} m the last place of a ship is {off:.3} pixels beside the one before, the camera moved {step:.2} m in the frame, and a model beside the area stays: {stays}",
            shift.length()
        ),
    )
}

/// The probe group `smoothing`.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![(
        "the smoothing goes on when the origin moves",
        history_stays(),
    )]
}
