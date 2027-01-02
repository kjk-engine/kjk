//! The scene's camera: where it starts (at the area's entry, or framing the
//! whole scene), the features the settings give it (temporal
//! anti-aliasing, HDR, ambient occlusion, the prepasses and the passes it
//! draws), its far plane, and the moves the console asks of it. The scene's
//! camera bundles are `scene`'s.

use bevy::camera::{CompositingSpace, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use console::{CameraPose, CameraRequest, CaptureTarget};

use crate::scene::{
    AREA_FAR, ActiveScenes, EYE_HEIGHT, FlyCamera, FrameSize, Headless, PrimaryScene, RenderOrigin,
    bounds, camera_transform, camera_view, to_bevy_world, to_game_world,
};
use crate::viewer::LoadedScene;

fn framing(scene: &LoadedScene) -> CameraPose {
    let (min, max) = bounds(&scene.models).unwrap_or((Vec3::splat(-1.0), Vec3::splat(1.0)));
    let centre = (min + max) / 2.0;
    let radius = ((max - min).length() / 2.0).max(0.1);
    let from = Vec3::new(0.55, 1.0, 0.35).normalize();
    let eye = centre + from * radius * 2.6;
    let look = (centre - eye).normalize();
    CameraPose {
        position: eye.to_array(),
        yaw: look.y.atan2(look.x).to_degrees(),
        pitch: look.z.asin().to_degrees(),
        fov: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraPipelineKey {
    hdr: bool,
    msaa: u32,
    motion: bool,
    ao_level: u8,
    depth_full: bool,
    normals: bool,
    pub enhanced: bool,
    bloom: bool,
    legacy_blend: bool,
    decode_before_bloom: bool,
    classic_dlss_guard: bool,
    ssr: u8,
    volumetrics: bool,
    exposure: bool,
    rt_direct: bool,
    rt_direct_in_shaders: bool,
    compute_shadow_rays_in_shaders: bool,
    rt_gi: bool,
    fitted_in_shaders: bool,
    traced_in_shaders: bool,
    sun_stencil_in_shaders: bool,
    cloud_shade_in_shaders: bool,
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct SceneCameraFeatures<'w> {
    temporal: Res<'w, crate::temporal::Temporal>,
    force_hdr: Option<Res<'w, crate::temporal::ForceHdrTarget>>,
    display: Option<Res<'w, crate::display::Display>>,
    lighting: Option<Res<'w, crate::rolloff::LightingMode>>,
    visual: Option<Res<'w, crate::visual_settings::VisualSettings>>,
    ao: Res<'w, crate::ambient_occlusion::AmbientOcclusion>,
    ao_supported: Res<'w, crate::ambient_occlusion::Supported>,
    forced: Res<'w, crate::prepasses::Forced>,
    load_check: Res<'w, crate::prepasses::LoadCheck>,
    ray_queries: Option<Res<'w, crate::render_options::RayQueries>>,
    scenes: Option<Res<'w, ActiveScenes>>,
}

/// What [`SceneCameraFeatures`] reads, for a check without a window.
#[cfg(feature = "probes")]
pub fn insert_features_for_probe(world: &mut World) {
    world.init_resource::<crate::temporal::Temporal>();
    world.init_resource::<crate::ambient_occlusion::AmbientOcclusion>();
    world.init_resource::<crate::ambient_occlusion::Supported>();
    world.insert_resource(crate::prepasses::Forced(None));
    world.init_resource::<crate::prepasses::LoadCheck>();
}

struct DerivedCameraFlags {
    msaa: Msaa,
    hdr: bool,
    dlss: bool,
    fsr: bool,
    enhanced: bool,
    visual: crate::visual_settings::VisualSettings,
    ao_level: Option<bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel>,
    depth_needed: bool,
    normals: bool,
    motion: bool,
    ssr_on: bool,
    vol_on: bool,
    exposure_on: bool,
    rt_direct_on: bool,
    rt_gi_on: bool,
    legacy_blend: bool,
    decode_before_bloom: bool,
    classic_dlss_guard: bool,
}

impl SceneCameraFeatures<'_> {
    /// Whether the cameras upscale with DLSS or FSR, or FSR is starting. FSR
    /// keeps one history for every camera, so a second camera that draws
    /// beside the scene's would show in the scene's frames. DLSS makes a
    /// context for each camera, which takes time and memory.
    pub fn vendor_upscaler(&self) -> bool {
        use crate::temporal::{Antialias, Upscaler};
        matches!(
            self.temporal.used,
            Antialias::Upscale(Upscaler::Dlss | Upscaler::Fsr, _)
        ) || self.temporal.fsr_starting.is_some()
    }

    fn derive(&self) -> DerivedCameraFlags {
        let used = self.temporal.used;
        let dlss = matches!(
            used,
            crate::temporal::Antialias::Upscale(crate::temporal::Upscaler::Dlss, _)
        );
        let fsr = matches!(
            used,
            crate::temporal::Antialias::Upscale(crate::temporal::Upscaler::Fsr, _)
        );
        let fsr_hdr = fsr || self.temporal.fsr_starting.is_some();
        let enhanced = self.lighting.as_deref().is_some_and(|l| l.enhanced());
        let hdr = dlss || fsr_hdr || enhanced || self.force_hdr.as_deref().is_some_and(|f| f.0);
        let msaa = used.msaa();
        let visual = crate::visual_settings::active(self.visual.as_deref());
        let ao_level = crate::ambient_occlusion::active_level(
            *self.ao,
            self.visual.as_deref(),
            self.lighting.as_deref().copied(),
            &self.temporal,
            self.ao_supported.0,
            msaa,
        );
        let traced = self.ray_queries.as_deref().is_some_and(|q| q.traced);
        let baked = crate::light_mode::untraced_or_expected(
            self.scenes.as_deref().and_then(ActiveScenes::primary),
        );
        let wanted = enhanced && hdr;
        let legacy_blend = wanted && msaa == Msaa::Off;
        let decode_before_bloom = wanted && msaa != Msaa::Off;
        let classic_dlss_guard = !enhanced && hdr && (dlss || fsr);
        let ssr_on = enhanced
            && hdr
            && msaa == Msaa::Off
            && visual.ssr_quality != crate::visual_settings::SsrQuality::Off;
        let vol_on = enhanced
            && hdr
            && msaa == Msaa::Off
            && visual.volumetrics_quality != crate::visual_settings::VolumetricsQuality::Off
            && visual.volumetrics_strength > 0.0;
        let exposure_on = (crate::exposure::metered_exposure_requested()
            || crate::exposure::reactive_mask_requested())
            && hdr
            && msaa == Msaa::Off
            && (enhanced || dlss || fsr);
        let lighting_mode = self
            .lighting
            .as_deref()
            .copied()
            .unwrap_or(crate::rolloff::LightingMode::Classic);
        let rt_direct_wanted =
            crate::rolloff::rt_direct_active_for(lighting_mode, baked, traced, visual.rt_direct);
        let rt_direct_on = legacy_blend && rt_direct_wanted;
        let rt_gi_on =
            legacy_blend && traced && (visual.rt_gi || rt_direct_wanted || visual.rt_reflections);
        let rt_needs = traced && (rt_direct_wanted || visual.rt_gi);
        let motion = used.temporal() || (legacy_blend && rt_needs);
        let normals = ao_level.is_some() || ssr_on || (legacy_blend && rt_needs);
        let depth_needed = motion
            || normals
            || vol_on
            || (legacy_blend
                && (visual.contact_shadows || visual.modern_water || visual.soft_particles));
        DerivedCameraFlags {
            msaa,
            hdr,
            dlss,
            fsr,
            enhanced,
            visual,
            ao_level,
            depth_needed,
            normals,
            motion,
            ssr_on,
            vol_on,
            exposure_on,
            rt_direct_on,
            rt_gi_on,
            legacy_blend,
            decode_before_bloom,
            classic_dlss_guard,
        }
    }

    /// Has the shaders compiled from now on hold what the cameras draw with,
    /// before the scene decides it (`game_render::spawn::spawn_scene`).
    /// `pipeline_key` reads the same switches, so this comes before it.
    pub fn note_shader_switches(&self) {
        use crate::render_options as options;
        let d = self.derive();
        options::set_rt_direct_in_shaders(d.rt_direct_on);
        options::set_compute_shadow_rays_in_shaders(options::compute_shadow_rays_active_for(
            self.ray_queries.as_deref().is_some_and(|q| q.traced),
            d.enhanced,
            crate::light_mode::in_shaders(),
            crate::shadows::shadow_debug_active(),
            d.hdr,
            d.msaa == Msaa::Off,
        ));
    }

    /// Key of the camera configuration that affects render pipeline specialization.
    pub fn pipeline_key(&self) -> CameraPipelineKey {
        let d = self.derive();
        let msaa_n = match d.msaa {
            Msaa::Sample2 => 2,
            Msaa::Sample4 => 4,
            _ => 1,
        };
        let ao_level = match d.ao_level {
            None => 0,
            Some(bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::Low) => 1,
            Some(bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::Medium) => 2,
            Some(bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::High)
            | Some(bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::Ultra)
            | Some(bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::Custom { .. }) => 3,
        };
        let depth_full = d.depth_needed
            || d.normals
            || d.motion
            || self.forced.0 == Some(crate::prepasses::DepthCoverage::Full)
            || (self.forced.0.is_none() && self.load_check.full);
        CameraPipelineKey {
            hdr: d.hdr,
            msaa: msaa_n,
            motion: d.motion,
            ao_level,
            depth_full,
            normals: d.normals,
            enhanced: d.enhanced,
            bloom: d.enhanced && d.hdr && d.visual.bloom_strength > 0.0,
            legacy_blend: d.legacy_blend,
            decode_before_bloom: d.decode_before_bloom,
            classic_dlss_guard: d.classic_dlss_guard,
            ssr: if d.ssr_on {
                d.visual.ssr_quality.as_u32() as u8
            } else {
                0
            },
            volumetrics: d.vol_on,
            exposure: d.exposure_on,
            rt_direct: d.rt_direct_on,
            rt_direct_in_shaders: crate::render_options::rt_direct_in_shaders(),
            compute_shadow_rays_in_shaders: crate::render_options::compute_shadow_rays_in_shaders(),
            rt_gi: d.rt_gi_on,
            fitted_in_shaders: crate::light_mode::in_shaders(),
            traced_in_shaders: crate::render_options::traced_in_shaders(),
            sun_stencil_in_shaders: crate::light_mode::sun_stencil_in_shaders(),
            cloud_shade_in_shaders: crate::light_mode::cloud_shade_in_shaders(),
        }
    }
}

/// Attaches the active temporal, HDR, AO, prepass, and Phase 1–6 pass
/// components to a newly spawned 3D scene camera so render frame 1 already
/// compiles the real scene and pass pipelines without multi-frame convergence.
pub fn attach_camera_features(camera: &mut EntityCommands, features: &SceneCameraFeatures) {
    let lighting = features.lighting.as_deref();
    let (msaa, hdr) = crate::temporal::apply_initial_to_camera(
        camera,
        &features.temporal,
        features.display.as_deref(),
        lighting,
    );
    let d = features.derive();
    if let Some(level) = d.ao_level {
        camera.insert(crate::ambient_occlusion::component(level));
    }
    crate::prepasses::apply_initial_to_camera(
        camera,
        &features.forced,
        &features.load_check,
        d.depth_needed,
        d.normals,
        d.motion,
    );
    crate::rolloff::apply_initial_to_camera(
        camera,
        lighting,
        &d.visual,
        hdr,
        msaa,
        d.dlss || d.fsr,
    );
    if d.ssr_on {
        camera.insert(crate::passes::SsrEnabled);
    }
    if d.vol_on {
        camera.insert(crate::passes::VolumetricsEnabled);
    }
    if d.exposure_on {
        camera.insert(crate::exposure::MeteredExposureEnabled);
    }
    if d.rt_direct_on {
        camera.insert(crate::passes::RtDirectEnabled);
    }
    if d.rt_gi_on {
        camera.insert(crate::passes::RtGiEnabled);
    }
}

/// Applies `attach_camera_features` to `entity` directly on `world`.
pub(crate) fn attach_camera_features_world(world: &mut World, entity: Entity) {
    let mut state = bevy::ecs::system::SystemState::<(Commands, SceneCameraFeatures)>::new(world);
    {
        if let Ok((mut commands, features)) = state.get_mut(world) {
            let mut camera = commands.entity(entity);
            attach_camera_features(&mut camera, &features);
        }
    }
    state.apply(world);
}

pub fn spawn_camera(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    headless: Res<Headless>,
    size: Res<FrameSize>,
    primary: PrimaryScene,
    origin: Option<Res<RenderOrigin>>,
    features: SceneCameraFeatures,
) {
    let target = if headless.0 {
        let (width, height) = (size.0, size.1);
        let mut image =
            Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
        // A screenshot copies the texture back to the CPU.
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let handle = images.add(image);
        commands.insert_resource(CaptureTarget::Image(handle.clone()));
        Some(RenderTarget::Image(handle.into()))
    } else {
        None
    };
    let Some(scene) = primary.get() else {
        let mut camera = commands.spawn((Camera2d, CompositingSpace::Srgb));
        if let Some(target) = target {
            camera.insert(target);
        }
        return;
    };
    let mut camera = commands.spawn(scene_camera_with_origin(scene, origin.as_deref()));
    if let Some(target) = target {
        camera.insert(target);
    }
    attach_camera_features(&mut camera, &features);
}

/// The menu's camera given way to `scene`'s, drawing into what it drew
/// into (a session started from the menu).
pub(crate) fn replace_camera(world: &mut World, scene: &LoadedScene) {
    let old: Vec<(Entity, Option<RenderTarget>)> = world
        .query_filtered::<(Entity, Option<&RenderTarget>), With<Camera2d>>()
        .iter(world)
        .map(|(entity, target)| (entity, target.cloned()))
        .collect();
    let target = old.first().and_then(|(_, target)| target.clone());
    for (entity, _) in old {
        world.despawn(entity);
    }
    let origin = world.get_resource::<RenderOrigin>().copied();
    let entity = {
        let mut camera = world.spawn(scene_camera_with_origin(scene, origin.as_ref()));
        if let Some(target) = target {
            camera.insert(target);
        }
        camera.id()
    };
    attach_camera_features_world(world, entity);
}

/// A scene's camera, at its entry (or framing it all), shifted by `origin` when active.
fn scene_camera_with_origin(scene: &LoadedScene, origin: Option<&RenderOrigin>) -> impl Bundle {
    let pose = match scene.entry {
        Some((position, direction)) => CameraPose {
            position: [position[0], position[1], position[2] + EYE_HEIGHT],
            yaw: direction[1].atan2(direction[0]).to_degrees(),
            pitch: -5.0,
            fov: None,
        },
        None => framing(scene),
    };
    let mut transform = camera_transform(&pose);
    if let Some(origin) = origin {
        transform.translation = to_bevy_world(Vec3::from_array(pose.position), Some(origin));
    }
    (
        camera_view(),
        transform,
        FlyCamera {
            yaw: pose.yaw,
            pitch: pose.pitch,
        },
    )
}

/// Gives the scene cameras the new area's far plane. A look file's sky may
/// stand farther than 1,000 m, such as the Refugee Landing Pad's sky dome
/// at about 1,105 m.
pub fn area_far_plane(
    primary: PrimaryScene,
    mut cameras: Query<&mut Projection, crate::lifecycle_view::SceneCamera>,
) {
    let Some(scene) = primary.get() else { return };
    apply_area_far_plane(scene, &mut cameras);
}

/// Applies `scene`'s far plane to all active scene cameras and updates `AREA_FAR`.
pub fn apply_area_far_plane(
    scene: &LoadedScene,
    cameras: &mut Query<&mut Projection, crate::lifecycle_view::SceneCamera>,
) {
    let far = scene
        .look
        .as_deref()
        .and_then(|look| look.view_far)
        .unwrap_or(PerspectiveProjection::default().far);
    AREA_FAR.store(far.to_bits(), std::sync::atomic::Ordering::Relaxed);
    for mut projection in cameras.iter_mut() {
        if matches!(&*projection, Projection::Perspective(p) if p.far != far)
            && let Projection::Perspective(perspective) = &mut *projection
        {
            perspective.far = far;
        }
    }
}

pub fn apply_camera_request(
    mut request: ResMut<CameraRequest>,
    origin: Option<Res<RenderOrigin>>,
    mut cameras: Query<(&mut Transform, &mut FlyCamera, &mut Projection)>,
) {
    let Some(pose) = request.0 else { return };
    for (mut transform, mut fly, mut projection) in &mut cameras {
        let mut next = camera_transform(&pose);
        if let Some(origin) = origin.as_deref() {
            next.translation = to_bevy_world(Vec3::from_array(pose.position), Some(origin));
        }
        *transform = next;
        fly.yaw = pose.yaw;
        fly.pitch = pose.pitch;
        if let (Some(fov), Projection::Perspective(perspective)) = (pose.fov, &mut *projection) {
            perspective.fov = fov.to_radians();
        }
    }
    if !cameras.is_empty() {
        request.0 = None;
    }
}

/// Where effects are seen from, in game-space units: the eye and the
/// view's left and up.
pub struct Eye {
    pub eye: Vec3,
    pub left: Vec3,
    pub up: Vec3,
}

/// The eye of a camera placed in Bevy's space.
pub fn eye_of(camera: &GlobalTransform) -> Eye {
    eye_of_with_origin(camera, None)
}

/// The eye of a camera placed in shifted Bevy space, converted back to
/// unshifted game-space coordinates using `origin`.
pub fn eye_of_with_origin(camera: &GlobalTransform, origin: Option<&RenderOrigin>) -> Eye {
    let to_game = crate::scene::game_to_bevy().inverse();
    let eye = match origin {
        Some(origin) => to_game_world(camera.translation(), Some(origin)) / asset_ja::UNIT,
        None => to_game * camera.translation() / asset_ja::UNIT,
    };
    Eye {
        eye,
        left: to_game * -camera.right().as_vec3(),
        up: to_game * camera.up().as_vec3(),
    }
}
