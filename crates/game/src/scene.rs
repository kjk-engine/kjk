//! What a run draws: nothing, one model, or a module's rooms. Owns the
//! camera (placed by the scene, by `camera` commands, and in a window by the
//! fly controls) and turns the scene's models into Bevy meshes.
//!
//! Everything stays in the game's space (Z up) under one root turned into
//! Bevy's (Y up).

#[cfg(feature = "probes")]
pub mod camera_room_probes;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};

use asset_odyssey::model::Matrix;
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::asset::RenderAssetUsages;
use bevy::camera::{CameraOutputMode, ClearColorConfig, CompositingSpace, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::{
    CompressedImageFormatSupport, CompressedImageFormats, ImageAddressMode, ImageFilterMode,
    ImageSampler, ImageSamplerDescriptor,
};
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::light::cluster::{ClusterConfig, GlobalClusterSettings};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::{
    BlendState, Extent3d, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
    TextureViewDimension,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::ShaderBuffer;
use bevy::render::view::{
    NoIndirectDrawing, ResolveCompositingSpaces, ResolvedCompositingSpace, prepare_view_targets,
};
use bevy::render::{Render, RenderApp, RenderSystems};
use console::{AnimationTime, CameraPose, CameraRequest, CaptureTarget, DumpFacts};

use crate::material::{
    self, AreaLight, GpuLight, LightList, Lighting, MAX_LIGHTS, OdysseyMaterial,
    OdysseyMaterialPlugin, Surface,
};
use crate::quad_list::{QuadList, Quads};
use crate::transforms::Transforms;
use crate::viewer::{LoadedScene, Placed, RoomView};

/// How far from 1 a skinned vertex's weights may add up and still count as
/// whole. A vertex whose weights do not add up is drawn pulled towards the
/// world's origin, outside any box its model's size can give it.
const WHOLE_WEIGHT: f32 = 0.01;

/// The frame size of a headless run unless `--size` says otherwise.
pub const HEADLESS_SIZE: (u32, u32) = (1280, 720);
/// The viewer's vertical field of view until a `camera` command sets one:
/// the camera styles' first.
const FOV_DEGREES: f32 = crate::viewer::DEFAULT_VIEW_ANGLE;
/// Eye height above the entry point, metres.
const EYE_HEIGHT: f32 = crate::cast::HEAD_M;
/// The scene camera's near clip plane (metres); its far one is Bevy's.
const NEAR_M: f32 = 0.05;

#[derive(Resource)]
pub struct Headless(pub bool);

/// The headless frame size (width, height).
#[derive(Resource)]
pub struct FrameSize(pub u32, pub u32);

#[derive(Resource)]
pub struct SceneContent(pub Box<LoadedScene>);

/// The camera's direction in game space, kept so the fly controls and
/// `camera` commands agree on it.
#[derive(Component)]
pub struct FlyCamera {
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
}

/// A module room's root entity: index into `LoadedScene::rooms`.
#[derive(Component)]
pub(crate) struct RoomOf(pub(crate) usize);

/// A placed model's root: its index in `LoadedScene::models` and its node
/// entities (in the model's node order), for systems that pose it live.
#[derive(Component)]
pub struct SceneModel {
    pub index: usize,
    pub nodes: Vec<Entity>,
}

/// How far outside a room's model (metres) the camera's eye may be and
/// still count as in that room when no walkable floor lies under it
/// (`Culling::eye_rooms`). A camera stopped against a wall can sit a
/// little past the wall's face.
const EYE_ROOM_MARGIN: f32 = 0.5;

/// What the room culling knows: each room's bounds (game space), from the
/// scene's spawn, and which rooms show.
#[derive(Resource, Default)]
pub(crate) struct Culling {
    /// Each room's model's corners, lowest and highest; `None` without one.
    bounds: Vec<Option<(Vec3, Vec3)>>,
    shown: Vec<bool>,
    /// The rooms the VIS and the fog pick, before the occlusion queries
    /// (`room_queries`) leave out those hidden behind walls.
    picked: Vec<bool>,
    /// Where the camera stood (its place and turn, in Bevy's space) when
    /// the rooms were last picked, by `cull_rooms` or by
    /// `cull_rooms_at_cut`. `None` before the first pick.
    picked_at: Option<(Vec3, Quat)>,
    /// The room the controlled character (the one the local seat's body
    /// is) last stood in. It stays when that character steps off every
    /// floor, as the original keeps its last room.
    controlled_room: Option<usize>,
    /// What the rooms give a fight's light (its room, the rooms it does
    /// not reach), worked out when the scene is spawned.
    pub(crate) fight: crate::fight_rooms::FightRooms,
}

/// Whether two boxes, each its lowest and highest corner, come within
/// `margin` of each other on every axis.
pub(crate) fn boxes_meet(
    (low, high): (Vec3, Vec3),
    (other_low, other_high): (Vec3, Vec3),
    margin: f32,
) -> bool {
    let margin = Vec3::splat(margin);
    (low - margin).cmple(other_high).all() && (high + margin).cmpge(other_low).all()
}

impl Culling {
    /// The box (game space) that holds every room of `rooms` but those
    /// that are only seen (a sky, whose bounds can hold the whole area);
    /// `None` without such a room.
    pub(crate) fn area(&self, rooms: &[RoomView]) -> Option<(Vec3, Vec3)> {
        (0..rooms.len())
            .filter(|&index| !crate::fight_rooms::seen_only(&rooms[index]))
            .filter_map(|index| self.bounds.get(index).copied().flatten())
            .reduce(|(low, high), (lower, higher)| (low.min(lower), high.max(higher)))
    }

    /// Whether room `room` shows now; every room before the first check.
    pub(crate) fn shows(&self, room: usize) -> bool {
        self.shown.get(room).copied().unwrap_or(true)
    }

    pub(crate) fn shown(&self) -> &[bool] {
        &self.shown
    }

    /// Puts in `out` the rooms whose model's bounds, grown by `margin`
    /// metres, meet the box from `low` to `high` (game space). A room that
    /// is only seen (a sky) is left out, because its bounds can hold the
    /// whole area. `out` stays empty for a box that meets no room.
    pub(crate) fn rooms_meeting(
        &self,
        rooms: &[RoomView],
        (low, high): (Vec3, Vec3),
        margin: f32,
        out: &mut Vec<usize>,
    ) {
        out.clear();
        out.extend((0..rooms.len().min(self.bounds.len())).filter(|&index| {
            !crate::fight_rooms::seen_only(&rooms[index])
                && self.bounds[index].is_some_and(|room| boxes_meet((low, high), room, margin))
        }));
    }

    /// The rooms the camera's eye at `eye` (game space) is in. Over a
    /// walkable floor it is the room of the topmost floor under `eye`
    /// (`room_at_z`). The third-person camera often stops against a wall,
    /// where no walkable floor lies under it. It is then in every room with
    /// a floor whose model's bounds, grown by `EYE_ROOM_MARGIN`, hold it,
    /// so a camera inside the wall between two rooms is in both. A room
    /// that is only seen (a sky) does not count, because its bounds can
    /// hold the whole area. A room whose walkmesh did not read counts.
    /// Outside every room it is in none (`None`), and then every room
    /// shows.
    fn eye_rooms(&self, rooms: &[RoomView], eye: Vec3) -> Option<Vec<usize>> {
        if let Some(room) = room_at_z(rooms, eye) {
            return Some(vec![room]);
        }
        let held: Vec<usize> = (0..rooms.len())
            .filter(|&index| !crate::fight_rooms::seen_only(&rooms[index]))
            .filter(|&index| {
                self.bounds
                    .get(index)
                    .copied()
                    .flatten()
                    .is_some_and(|(low, high)| {
                        let margin = Vec3::splat(EYE_ROOM_MARGIN);
                        eye.cmpge(low - margin).all() && eye.cmple(high + margin).all()
                    })
            })
            .collect();
        (!held.is_empty()).then_some(held)
    }

    /// Remembers the room the controlled character stands in, `room` of
    /// `count` rooms. A controlled character off every floor (`None`) or a
    /// room past the scene's last one (left over from the scene before)
    /// changes nothing. Returns whether the remembered room changed.
    fn see_controlled(&mut self, room: Option<usize>, count: usize) -> bool {
        let changed = room.is_some_and(|room| room < count && self.controlled_room != Some(room));
        if changed {
            self.controlled_room = room;
        }
        changed
    }

    /// The rooms whose lists decide what shows: the rooms the camera is in
    /// (`eye_rooms`, `camera`) and the room the controlled character last
    /// stood in. The original picks the room from the controlled character
    /// alone. The camera here can stand further away, in a room that the
    /// controlled character's room does not list, so the camera's room
    /// counts too. The controlled character's room always counts, so a
    /// camera in a neighbouring room never hides what the controlled
    /// character's room lists. A camera in no room (a cutscene or a free
    /// camera) gives `None`, and then every room shows.
    fn shown_from(&self, camera: Option<Vec<usize>>) -> Option<Vec<usize>> {
        let mut here = camera?;
        if let Some(controlled) = self.controlled_room
            && !here.contains(&controlled)
        {
            here.push(controlled);
        }
        Some(here)
    }

    /// Whether room `room` shows to an eye at `eye` (game space) standing
    /// in the rooms `here` (`shown_from`). The rooms linked with any room of
    /// `here` show (`fight_rooms::linked`). That covers the rooms either
    /// VIS lists and the rooms that are only seen, such as the Ebon Hawk's
    /// space outside its cockpit (003eboq). In an area with fog, any room some part of
    /// which is nearer the eye than `fog_far` also shows, because the fog
    /// would not yet hide it all (Q-0305). K1 draws only the VIS's rooms, so
    /// a room its designers thought the bar hid shows the fog colour through
    /// an archway. Without fog only the linked rooms show. Every room would
    /// pass the fog's test there, and the rooms behind walls would cost a
    /// full shading of each fragment they cover. In no room all rooms
    /// show.
    fn room_visible(
        &self,
        rooms: &[RoomView],
        here: Option<&[usize]>,
        eye: Vec3,
        fog_far: f32,
        room: usize,
    ) -> bool {
        let near = || {
            self.bounds
                .get(room)
                .copied()
                .flatten()
                .is_none_or(|(low, high)| {
                    eye.clamp(low, high).distance_squared(eye) < fog_far * fog_far
                })
        };
        match here {
            Some(here) => {
                here.iter()
                    .any(|&here| crate::fight_rooms::linked(rooms, here, room))
                    || (fog_far.is_finite() && near())
            }
            None => true,
        }
    }

    /// Which of `rooms` show to an eye at `eye` (game space), one flag per
    /// room, before the occlusion queries. `here` holds the rooms whose
    /// lists decide what shows (`shown_from`). The fog ends `fog_far`
    /// metres from the eye, or never in an area without fog
    /// (`room_visible`).
    fn pick(
        &self,
        rooms: &[RoomView],
        here: Option<&[usize]>,
        eye: Vec3,
        fog_far: f32,
    ) -> Vec<bool> {
        (0..rooms.len())
            .map(|index| self.room_visible(rooms, here, eye, fog_far, index))
            .collect()
    }
}

/// The names of the rooms `current` of `rooms`, joined by a plus. Off every
/// floor the camera can be in two rooms at once, and then both are named.
/// `None` when the camera is in no room.
fn room_names(rooms: &[RoomView], current: Option<&[usize]>) -> Option<String> {
    current.map(|here| {
        (here.iter())
            .map(|&index| rooms[index].name.as_str())
            .collect::<Vec<_>>()
            .join("+")
    })
}

/// Logs the line a change of the picked rooms writes, such as
/// "room m01aa_07a: 12 of 15 rooms visible". `name` is the camera's room or
/// rooms (`room_names`), and `picked` holds one flag per room. When `cut`
/// is set, the rooms were picked on the frame of a camera cut
/// (`cull_rooms_at_cut`), and the line ends with "after a camera cut".
fn log_picked(name: Option<&str>, picked: &[bool], cut: bool) {
    info!(
        "room {}: {} of {} rooms visible{}",
        name.unwrap_or("(none)"),
        picked.iter().filter(|&&shown| shown).count(),
        picked.len(),
        if cut { " after a camera cut" } else { "" }
    );
}

/// The tag a mesh of room `room` carries. It is the room's index plus 1,
/// so a mesh with no tag (0) is in no room (`odyssey_light_list.wesl` `mesh_room`).
fn room_tag(room: usize) -> bevy::mesh::MeshTag {
    bevy::mesh::MeshTag::new(room as u32 + 1)
}

/// The `MeshTag` of a mesh of model `model`, a character's or a
/// placeable's: the model with `shadows::OWNER_TAG` set. Its own capsules
/// or box cast no shadow on it (`odyssey_shadows.wesl`'s `near_casters`).
fn owner_tag(model: usize) -> bevy::mesh::MeshTag {
    bevy::mesh::MeshTag::new(crate::shadows::OWNER_TAG | model as u32)
}

pub fn span(points: impl IntoIterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
    points.into_iter().fold(None, |span, at| match span {
        None => Some((at, at)),
        Some((low, high)) => Some((low.min(at), high.max(at))),
    })
}

/// The corners of a placed model's meshes, lowest and highest (game space).
fn model_bounds(placed: &crate::viewer::Placed) -> Option<(Vec3, Vec3)> {
    let frame = placement(placed);
    span(placed.ir.meshes.iter().flat_map(|mesh| {
        let node = frame * to_mat4(&placed.ir.nodes[mesh.node].world);
        mesh.positions
            .iter()
            .map(move |p| node.transform_point3(Vec3::from_array(*p)))
    }))
}

/// The bounds of each room of `loaded` (game space).
pub(crate) fn room_bounds(loaded: &crate::viewer::LoadedScene) -> Vec<Option<(Vec3, Vec3)>> {
    (loaded.rooms.iter())
        .map(|room| {
            room.model
                .and_then(|model| model_bounds(&loaded.models[model]))
        })
        .collect()
}

/// The model's corners in its own frame, before it is placed: the lowest
/// and the highest of its meshes' vertices at rest.
pub fn local_bounds(placed: &crate::viewer::Placed) -> Option<(Vec3, Vec3)> {
    span(placed.ir.meshes.iter().flat_map(|mesh| {
        let node = to_mat4(&placed.ir.nodes[mesh.node].world);
        mesh.positions
            .iter()
            .map(move |p| node.transform_point3(Vec3::from_array(*p)))
    }))
}

/// The triangles of a model's meshes in its own frame, before it is
/// placed, at rest. A face naming a vertex its mesh does not have is left
/// out.
pub fn local_triangles(ir: &asset_odyssey::model::ModelIr) -> Vec<[Vec3; 3]> {
    ir.meshes
        .iter()
        .flat_map(|mesh| {
            let node = to_mat4(&ir.nodes[mesh.node].world);
            let corner = move |index: u32| {
                let p = mesh.positions.get(index as usize)?;
                Some(node.transform_point3(Vec3::from_array(*p)))
            };
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(move |&[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?]))
        })
        .collect()
}

/// The room the controlled character stands in (`room_at` under its
/// feet), found each frame; `None` off every floor.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ControlledRoom(pub Option<usize>);

/// Where the controlled character stands (game space, metres): its feet
/// as the sim presents them, else (the viewers, no sim) on the floor
/// under the camera (the eye height under it off every floor).
#[derive(Resource, Default, Clone, Copy, PartialEq, Debug)]
pub(crate) struct ControlledAt(pub Option<Vec3>);

/// What a scene spawned at its top level: despawned (with everything
/// under it) when the next scene replaces it.
#[derive(Component)]
pub(crate) struct SceneEntity;

/// The scene's root, game space (metres, +Z up) turned to Bevy's: models
/// placed in the world hang from it.
#[derive(Component)]
pub struct SceneRoot;

pub struct ScenePlugin;

/// Where the lights the materials read are picked for the camera.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct LightsPicked;

/// Where the blades are drawn: after the transforms, before the meshes'
/// changes are sent on.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BladesDrawn;

/// Where the rooms the camera sees are picked (`Culling`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct RoomsCulled;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::warmup::WarmupPlugin,
            crate::room_queries::RoomQueriesPlugin,
            crate::redo::RedoPlugin,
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
        app.add_plugins(ExtractComponentPlugin::<EncodedView>::default());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(
                Render,
                keep_encoded_views
                    .in_set(RenderSystems::CreateViews)
                    .after(ResolveCompositingSpaces)
                    .before(prepare_view_targets),
            );
        }
        app.add_plugins(crate::visual_settings::VisualSettingsPlugin)
            .add_plugins(crate::shader_checks::ShaderDiskPlugin)
            .add_plugins((
                OdysseyMaterialPlugin,
                crate::shell::ShellPlugin,
                crate::scene_fx::EffectsPlugin,
                crate::heat_haze::HeatHazePlugin,
                crate::glow_shell::GlowShellPlugin,
                crate::speed_blur::SpeedBlurPlugin,
                crate::temporal::TemporalPlugin,
                crate::rolloff::RollOffPlugin,
                crate::own_fx::OwnFxPlugin,
                crate::grass::GrassPlugin,
                crate::dangly::DanglyPlugin,
                crate::wind::WindPlugin,
                crate::weather::WeatherPlugin,
                crate::shadows::ShadowsPlugin,
                crate::shadow_tiles::ShadowTilesPlugin,
            ))
            .add_plugins((
                crate::light_probes::LightProbesPlugin,
                crate::saber_capsule::SaberCapsulePlugin,
                crate::ray_structures::RayStructuresPlugin,
                crate::effects_quality::EffectsQualityPlugin,
                crate::ambient_occlusion::AmbientOcclusionPlugin,
                crate::prepasses::PrepassesPlugin,
                crate::legacy_blend::LegacyBlendPlugin,
                crate::ssr::SsrPlugin,
                crate::volumetrics::VolumetricsPlugin,
                crate::exposure::ExposurePlugin,
                crate::rt_gi::RtGiPlugin,
                crate::rt_direct::RtDirectPlugin,
                crate::fixed_bounds::FixedBoundsPlugin,
                crate::loose_view::LooseViewPlugin,
                crate::entity_cull::EntityCullPlugin,
            ))
            .add_plugins((
                crate::detail_normals::DetailNormalsPlugin,
                crate::surroundings::SurroundingsPlugin,
            ))
            .add_plugins(crate::atmosphere::WeatherAndFogPlugin)
            .add_systems(Startup, spawn_camera)
            .add_systems(Update, crate::walk::step)
            .add_systems(
                Update,
                // The warm-up reads the new meshes before their data goes
                // to the render world.
                (
                    forget_animated,
                    update_water_sdf,
                    spawn_scene,
                    clear_to_fog,
                    area_far_plane,
                    crate::warmup::start,
                )
                    .chain()
                    .run_if(resource_exists_and_changed::<SceneContent>)
                    .before(apply_camera_request),
            )
            .init_resource::<Culling>()
            .init_resource::<ControlledRoom>()
            .init_resource::<ControlledAt>()
            .init_resource::<SceneLights>()
            .init_resource::<CarriedLights>()
            .init_resource::<crate::blaster_view::ShotLights>()
            .init_resource::<BladeLights>()
            .init_resource::<AnimatedMaterials>()
            .init_resource::<LiveBlades>()
            .init_resource::<DrawnBlades>()
            .init_resource::<RetiredBlades>()
            .add_systems(
                Update,
                (
                    crate::loose_view::orbit,
                    apply_camera_request,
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
        add_cut_culling(app);
    }

    fn finish(&self, app: &mut App) {
        let blocks = app
            .world()
            .get_resource::<CompressedImageFormatSupport>()
            .is_some_and(|support| support.0.contains(CompressedImageFormats::BC));
        BLOCKS_ON_GPU.store(blocks, Ordering::Relaxed);
        if let Some(device) = app.world().get_resource::<RenderDevice>() {
            let side = device.limits().max_texture_dimension_2d;
            TEXTURE_SIDE.store(side, Ordering::Relaxed);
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

/// The game's Z-up space to Bevy's Y-up: game +Z becomes +Y and game +Y
/// becomes -Z (Bevy's forward).
pub fn game_to_bevy() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

pub fn to_mat4(m: &Matrix) -> Mat4 {
    loose_wear::skin::to_mat4(m)
}

/// A camera transform in Bevy space from a game-space pose.
pub(crate) fn camera_transform(pose: &CameraPose) -> Transform {
    let (yaw, pitch) = (pose.yaw.to_radians(), pose.pitch.to_radians());
    let direction = Vec3::new(
        yaw.cos() * pitch.cos(),
        yaw.sin() * pitch.cos(),
        pitch.sin(),
    );
    let rotation = game_to_bevy();
    Transform::from_translation(rotation * Vec3::from_array(pose.position))
        .looking_to(rotation * direction, Vec3::Y)
}

/// Where a placed model's root sits in game space: its offset, turned by
/// its facing, then its attachment (a head's `headhook`).
pub fn placement(placed: &Placed) -> Mat4 {
    let frame = Mat4::from_rotation_translation(
        Quat::from_rotation_z(placed.facing),
        Vec3::from_array(placed.offset),
    );
    match &placed.attach {
        Some(attach) => frame * to_mat4(attach),
        None => frame,
    }
}

/// Where a mesh of `placed` is kept. A skinned mesh stays in main memory
/// too: a cut reads it (`severing`), and so do a body's marks
/// (`body_marks`), a head's too. Every other mesh is kept only where it is
/// drawn.
pub(crate) fn mesh_usage(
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

/// The pose that frames a lone model: from its front (models face the
/// game's +Y), a little to the side and above, far enough to fit it.
/// The game-space box `models`' meshes fill at rest; `None` for none.
pub(crate) fn bounds(models: &[Placed]) -> Option<(Vec3, Vec3)> {
    bounds_where(models, |_| true)
}

/// The same, of the meshes `keep` keeps.
pub(crate) fn bounds_where<'a>(
    models: impl IntoIterator<Item = &'a Placed>,
    keep: impl Fn(&asset_odyssey::model::MeshIr) -> bool,
) -> Option<(Vec3, Vec3)> {
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for placed in models {
        for mesh in placed.ir.meshes.iter().filter(|mesh| keep(mesh)) {
            let world = to_mat4(&placed.ir.nodes[mesh.node].world);
            for p in &mesh.positions {
                let v = placement(placed)
                    .transform_point3(world.transform_point3(Vec3::from_array(*p)));
                min = min.min(v);
                max = max.max(v);
            }
        }
    }
    (min.x <= max.x).then_some((min, max))
}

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
pub(crate) struct CameraPipelineKey {
    hdr: bool,
    msaa: u32,
    motion: bool,
    ao_level: u8,
    depth_full: bool,
    normals: bool,
    enhanced: bool,
    bloom: bool,
    legacy_blend: bool,
    decode_before_bloom: bool,
    classic_dlss_guard: bool,
    ssr: u8,
    volumetrics: bool,
    exposure: bool,
    rt_direct: bool,
    rt_gi: bool,
    fitted_in_shaders: bool,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct SceneCameraFeatures<'w> {
    temporal: Res<'w, crate::temporal::Temporal>,
    display: Option<Res<'w, crate::display::Display>>,
    lighting: Option<Res<'w, crate::rolloff::LightingMode>>,
    visual: Option<Res<'w, crate::visual_settings::VisualSettings>>,
    ao: Res<'w, crate::ambient_occlusion::AmbientOcclusion>,
    ao_supported: Res<'w, crate::ambient_occlusion::Supported>,
    forced: Res<'w, crate::prepasses::Forced>,
    load_check: Res<'w, crate::prepasses::LoadCheck>,
    ray_queries: Option<Res<'w, crate::ray_structures::RayQueries>>,
    scene: Option<Res<'w, SceneContent>>,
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
    pub(crate) fn vendor_upscaler(&self) -> bool {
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
        let hdr = dlss || fsr_hdr || enhanced;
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
        let baked = self.scene.as_deref().is_some_and(|s| s.0.baked);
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

    /// Key of the camera configuration that affects render pipeline specialization.
    pub(crate) fn pipeline_key(&self) -> CameraPipelineKey {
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
            rt_gi: d.rt_gi_on,
            fitted_in_shaders: crate::fitted_lights::in_shaders(),
        }
    }
}

/// Attaches the active temporal, HDR, AO, prepass, and Phase 1–6 pass
/// components to a newly spawned 3D scene camera so render frame 1 already
/// compiles the real scene and pass pipelines without multi-frame convergence.
pub(crate) fn attach_camera_features(camera: &mut EntityCommands, features: &SceneCameraFeatures) {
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
        camera.insert(crate::ssr::SsrEnabled);
    }
    if d.vol_on {
        camera.insert(crate::volumetrics::VolumetricsEnabled);
    }
    if d.exposure_on {
        camera.insert(crate::exposure::MeteredExposureEnabled);
    }
    if d.rt_direct_on {
        camera.insert(crate::rt_direct::RtDirectEnabled);
    }
    if d.rt_gi_on {
        camera.insert(crate::rt_gi::RtGiEnabled);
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

fn spawn_camera(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    headless: Res<Headless>,
    size: Res<FrameSize>,
    scene: Option<Res<SceneContent>>,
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
    let Some(scene) = scene else {
        let mut camera = commands.spawn((Camera2d, CompositingSpace::Srgb));
        if let Some(target) = target {
            camera.insert(target);
        }
        return;
    };
    let mut camera = commands.spawn(scene_camera(&scene.0));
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
    let entity = {
        let mut camera = world.spawn(scene_camera(scene));
        if let Some(target) = target {
            camera.insert(target);
        }
        camera.id()
    };
    attach_camera_features_world(world, entity);
}

/// A scene's camera, at its entry (or framing it all).
fn scene_camera(scene: &LoadedScene) -> impl Bundle {
    let pose = match scene.entry {
        Some((position, direction)) => CameraPose {
            position: [position[0], position[1], position[2] + EYE_HEIGHT],
            yaw: direction[1].atan2(direction[0]).to_degrees(),
            pitch: -5.0,
            fov: None,
        },
        None => framing(scene),
    };
    (
        camera_view(),
        camera_transform(&pose),
        FlyCamera {
            yaw: pose.yaw,
            pitch: pose.pitch,
        },
    )
}

/// What a scene's camera sees with, which every pipeline it draws with
/// depends on (`warmup::prewarm` makes one the same). Heat haze, glow
/// shells, refraction, speed blur, ring distortion and the modern water read
/// the transmission texture, which Bevy binds only for a camera with
/// `ScreenSpaceTransmission`.
pub(crate) fn camera_view() -> impl Bundle {
    (
        Camera3d::default(),
        bevy::pbr::ScreenSpaceTransmission::default(),
        crate::heat_haze::KeepTransmission,
        encoded_view(),
        Projection::Perspective(PerspectiveProjection {
            fov: FOV_DEGREES.to_radians(),
            ..view_clip()
        }),
    )
}

/// The scene camera's clip planes (`NEAR_M`, and the area's far plane), which
/// a view that set its own (a minigame's) puts back when it gives the
/// camera up.
pub(crate) fn view_clip() -> PerspectiveProjection {
    PerspectiveProjection {
        near: NEAR_M,
        far: f32::from_bits(AREA_FAR.load(std::sync::atomic::Ordering::Relaxed)),
        ..default()
    }
}

/// The loaded area's far plane, in metres: Bevy's 1,000 m, unless the
/// area's look file sets its own (`look_file::Look::view_far`).
static AREA_FAR: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1000.0_f32.to_bits());

/// Gives the scene cameras the new area's far plane. A look file's sky may
/// stand farther than 1,000 m, such as the Refugee Landing Pad's sky dome
/// at about 1,105 m.
fn area_far_plane(
    scene: Res<SceneContent>,
    mut cameras: Query<&mut Projection, crate::lifecycle_view::SceneCamera>,
) {
    let far = scene
        .0
        .look
        .as_deref()
        .and_then(|look| look.view_far)
        .unwrap_or(PerspectiveProjection::default().far);
    AREA_FAR.store(far.to_bits(), std::sync::atomic::Ordering::Relaxed);
    for mut projection in &mut cameras {
        if matches!(&*projection, Projection::Perspective(p) if p.far != far)
            && let Projection::Perspective(perspective) = &mut *projection
        {
            perspective.far = far;
        }
    }
}

/// How every camera drawing onto the world's target draws: blending in
/// the stored (gamma-encoded) values, as the games' fixed-function
/// hardware blended in its framebuffer, with no tonemapping or dithering.
/// The main texture keeps encoded values and the shaders output them; Bevy
/// decodes once on the way to the window or the frame's sRGB image, which
/// stores them back unchanged. The texture is `Rgba8Unorm`. Under DLSS and
/// under the options' Enhanced lighting it is `Rgba16Float`, and its
/// values are still encoded (`temporal`, `rolloff`). The cameras on a target share
/// the world's main texture only while they agree on this.
pub(crate) fn encoded_view() -> impl Bundle {
    (
        Tonemapping::None,
        DebandDither::Disabled,
        CompositingSpace::Srgb,
        EncodedView,
    )
}

/// On a camera made by `encoded_view`.
///
/// Bevy 0.20 accepts `CompositingSpace::Srgb` only on a `Camera2d` and its
/// stack. On a `Camera3d` it still gives the view its `Rgba8Unorm` texture,
/// but it resolves the view's space to linear. Bevy would then clear the
/// texture with linear values and copy it to the window without decoding it,
/// so every encoded value would be encoded a second time.
/// `keep_encoded_views` resolves these views to sRGB again after Bevy.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct EncodedView;

/// Puts back the sRGB space of every view made by `encoded_view`, after Bevy
/// resolved it to linear. The clear and the final copy to the window read it.
fn keep_encoded_views(mut views: Query<&mut ResolvedCompositingSpace, With<EncodedView>>) {
    for mut space in &mut views {
        if space.0 != Some(CompositingSpace::Srgb) {
            space.0 = Some(CompositingSpace::Srgb);
        }
    }
}

/// A camera drawing over the world on its target, at `order` (the fade,
/// the loading screen, the HUD, the screens, a movie): it does not clear,
/// and its frame replaces what the cameras before it left on the target.
/// They share the world's main texture (`encoded_view`), so each one's
/// frame already holds theirs; Bevy would blend it over their copy by the
/// world's alpha instead, and wherever the world wrote less than one (a
/// textured creature's alpha, a blended surface) the frame as it stood
/// before this camera drew (no bars, no fade) showed through.
pub(crate) fn over_world(order: isize) -> Camera {
    Camera {
        order,
        clear_color: ClearColorConfig::None,
        output_mode: CameraOutputMode::Write {
            blend_state: Some(BlendState::REPLACE),
            clear_color: ClearColorConfig::None,
        },
        ..default()
    }
}

/// What a `StandardMaterial` must be given to show `color` on the
/// world's encoded target: Bevy's shaders output linear values, which the
/// target stores as they are, so `color`'s encoded values go in as linear.
pub(crate) fn stored(color: Color) -> Color {
    let [red, green, blue, alpha] = color.to_srgba().to_f32_array();
    Color::linear_rgba(red, green, blue, alpha)
}

fn apply_camera_request(
    mut request: ResMut<CameraRequest>,
    mut cameras: Query<(&mut Transform, &mut FlyCamera, &mut Projection)>,
) {
    let Some(pose) = request.0 else { return };
    for (mut transform, mut fly, mut projection) in &mut cameras {
        *transform = camera_transform(&pose);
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

/// How the fly controls take the keys and the mouse, where a program sets
/// it (the level editor). Without it, W, A, S, D, Q and E always fly and the
/// right mouse button looks.
#[derive(Resource, Default)]
pub struct FlyControls {
    /// The keys fly only while the right mouse button is held, as in a
    /// scene editor's viewport: the same keys pick tools otherwise.
    pub keys_need_look: bool,
    /// Nothing moves the camera: a text field has the keys, or the pointer
    /// is over a panel.
    pub paused: bool,
    /// The keys that fly, as the program sets them (the level editor's
    /// keys file). Without them, W, A, S, D, Q and E fly and Shift flies
    /// faster.
    pub keys: Option<FlyKeys>,
}

/// The keys that fly the camera: each direction's, and those that fly
/// faster while held.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlyKeys {
    pub forward: Vec<KeyCode>,
    pub back: Vec<KeyCode>,
    pub left: Vec<KeyCode>,
    pub right: Vec<KeyCode>,
    pub down: Vec<KeyCode>,
    pub up: Vec<KeyCode>,
    pub faster: Vec<KeyCode>,
}

impl FlyKeys {
    /// W, A, S, D, Q and E, and Shift to fly faster.
    fn standard() -> FlyKeys {
        FlyKeys {
            forward: vec![KeyCode::KeyW],
            back: vec![KeyCode::KeyS],
            left: vec![KeyCode::KeyA],
            right: vec![KeyCode::KeyD],
            down: vec![KeyCode::KeyQ],
            up: vec![KeyCode::KeyE],
            faster: vec![KeyCode::ShiftLeft],
        }
    }
}

/// The way a free camera looking along `yaw` and `pitch` (degrees, the
/// pitch above the level) flies forward, and the way to its right, which
/// stays level (game space).
pub(crate) fn fly_axes(yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let forward = Vec3::new(
        yaw.cos() * pitch.cos(),
        yaw.sin() * pitch.cos(),
        pitch.sin(),
    );
    (forward, Vec3::new(yaw.sin(), -yaw.cos(), 0.0))
}

type FlyCameraOwners<'w> = (
    Option<Res<'w, crate::play_view::View>>,
    Option<Res<'w, crate::photo_mode::PhotoMode>>,
    Option<Res<'w, crate::minigame_view::MinigameView>>,
);

/// WASD to move, Q/E down and up, Shift faster, right mouse button to look.
/// In walk mode (`walk`) the mouse also looks while the game holds the
/// cursor, and nothing moves while a screen is open (a bug report's box
/// takes typing).
pub(crate) fn fly(
    (time, controls): (Res<Time>, Option<Res<FlyControls>>),
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    motion: Option<Res<AccumulatedMouseMotion>>,
    (screens, windows): (
        Option<Res<crate::ui_view::UiOpen>>,
        Query<&bevy::window::CursorOptions, With<bevy::window::PrimaryWindow>>,
    ),
    (play, photo, minigame): FlyCameraOwners<'_>,
    mut cameras: Query<(&mut Transform, &mut FlyCamera)>,
) {
    if play.is_some_and(|view| !view.is_fixed())
        || photo
            .as_deref()
            .is_some_and(crate::photo_mode::PhotoMode::is_on)
        || minigame
            .as_deref()
            .is_some_and(crate::minigame_view::MinigameView::is_drawn)
    {
        return;
    }
    let (Some(keys), Some(buttons), Some(motion)) = (keys, buttons, motion) else {
        return;
    };
    if controls.as_ref().is_some_and(|controls| controls.paused) {
        return;
    }
    let walk = crate::walk::on();
    if walk && screens.is_some_and(|open| open.0) {
        return;
    }
    let grabbed = walk
        && windows
            .iter()
            .any(|cursor| cursor.grab_mode != bevy::window::CursorGrabMode::None);
    let keys_fly = !controls
        .as_ref()
        .is_some_and(|controls| controls.keys_need_look)
        || buttons.pressed(MouseButton::Right)
        || grabbed;
    for (mut transform, mut fly) in &mut cameras {
        let turned = (buttons.pressed(MouseButton::Right) || grabbed) && motion.delta != Vec2::ZERO;
        if turned {
            fly.yaw -= motion.delta.x * 0.15;
            let most = crate::sim_host::pitch_limit();
            fly.pitch = (fly.pitch - motion.delta.y * 0.15).clamp(-most, most);
        }
        let (forward, right) = fly_axes(fly.yaw, fly.pitch);
        let standard;
        let fly_keys = match controls
            .as_ref()
            .and_then(|controls| controls.keys.as_ref())
        {
            Some(fly_keys) => fly_keys,
            None => {
                standard = FlyKeys::standard();
                &standard
            }
        };
        let mut step = Vec3::ZERO;
        for (codes, direction) in [
            (&fly_keys.forward, forward),
            (&fly_keys.back, -forward),
            (&fly_keys.right, right),
            (&fly_keys.left, -right),
            (&fly_keys.up, Vec3::Z),
            (&fly_keys.down, -Vec3::Z),
        ] {
            if keys_fly && keys.any_pressed(codes.iter().copied()) {
                step += direction;
            }
        }
        if !turned && step == Vec3::ZERO {
            continue;
        }
        let speed = if keys.any_pressed(fly_keys.faster.iter().copied()) {
            20.0
        } else {
            5.0
        };
        let rotation = game_to_bevy();
        let game_position = rotation.inverse() * transform.translation
            + step.normalize_or_zero() * speed * time.delta_secs();
        *transform = camera_transform(&CameraPose {
            position: game_position.to_array(),
            yaw: fly.yaw,
            pitch: fly.pitch,
            fov: None,
        });
    }
}

/// Whether the GPU samples BC formats, so DXT textures upload as their
/// blocks (set once the render device is up; until then, and without it,
/// they are decoded to RGBA8).
static BLOCKS_ON_GPU: AtomicBool = AtomicBool::new(false);

/// The longest side of a texture the GPU takes, in texels. It is set once
/// the render device is up. Until then it is wgpu's default limit, which
/// the GPUs the game runs on meet.
static TEXTURE_SIDE: AtomicU32 = AtomicU32::new(8192);

/// The longest side of a texture the GPU takes (`TEXTURE_SIDE`).
pub(crate) fn texture_side() -> u32 {
    TEXTURE_SIDE.load(Ordering::Relaxed)
}

/// `texture` reduced to fit the GPU (`TextureIr::within`). `None` when it
/// fits as it is. The first time a texture `name` (or, without one, a size)
/// is reduced, a warning says so.
pub(crate) fn fit_to_gpu(texture: &TextureIr, name: Option<&str>) -> Option<TextureIr> {
    let fitted = texture.within(texture_side())?;
    static WARNED: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());
    let mut warned = WARNED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (width, height) = (texture.width, texture.height);
    let what = name.map_or_else(|| format!("a texture of {width}x{height}"), str::to_string);
    if warned.insert(what.clone()) {
        warn!(
            "{what} ({width}x{height}) is larger than this GPU takes ({} texels a side); \
             it is drawn at {}x{}",
            texture_side(),
            fitted.width,
            fitted.height
        );
    }
    Some(fitted)
}

/// The anisotropic filtering every texture uploaded from now on samples
/// with (the options' Anisotropic Filtering, `Settings::anisotropy`). A
/// texture keeps the filtering it was uploaded with, so a change applies
/// when the next area uploads its textures.
static ANISOTROPY: AtomicU16 = AtomicU16::new(16);

/// Sets the anisotropic filtering of textures uploaded from now on: 1
/// (off), 2, 4, 8 or 16.
pub(crate) fn set_anisotropy(samples: u16) {
    ANISOTROPY.store(samples, Ordering::Relaxed);
}

/// `texture` for any material: a DXT1 with holes is decoded (its holes
/// opaque black), as only the scene's material samples it as the games did.
pub(crate) fn image(texture: &TextureIr) -> Image {
    if texture.encoding == Encoding::Bc1Holes {
        return upload(&texture.decoded());
    }
    upload(texture)
}

/// `texture` for the scene's material (`OdysseyMaterial`), which takes a
/// texture without alpha as opaque (`opaque_texture`): DXT1 with holes
/// stays in blocks.
pub(crate) fn material_image(texture: &TextureIr) -> Image {
    upload(texture)
}

/// A flip-book texture's frames (`proceduretype cycle`), one image each,
/// and its rate; none for a texture of one frame.
pub(crate) fn flipbook_images(
    texture: &TextureIr,
    images: &mut Assets<Image>,
) -> Option<(Vec<Handle<Image>>, f32)> {
    let (_, fps) = flipbook_rate(texture)?;
    let handles = texture
        .frame_mips
        .iter()
        .map(|mips| images.add(frame_image(texture, mips)))
        .collect();
    Some((handles, fps))
}

/// The image of one of a flip-book texture's frames, its levels `mips`.
fn frame_image(texture: &TextureIr, mips: &[Vec<u8>]) -> Image {
    material_image(&TextureIr {
        mips: mips.to_vec(),
        frame_mips: Vec::new(),
        faces: Vec::new(),
        facts: texture.facts.clone(),
        ..*texture
    })
}

/// The frame a flip-book of `count` frames at `fps` shows `seconds` in. As
/// TSL's executable plays one (its cycling texture controller), each frame
/// shows for `1 / fps` seconds, then the next, back to the first after the
/// last.
pub(crate) fn flipbook_frame(count: usize, fps: f32, seconds: f32) -> usize {
    let frames = count as f32;
    let at = (seconds * fps).rem_euclid(frames);
    (at.floor() as usize).min(count.saturating_sub(1))
}

fn upload(texture: &TextureIr) -> Image {
    // A texture read by name was fitted when it was read (`viewer::texture`);
    // this catches any other.
    if let Some(fitted) = fit_to_gpu(texture, None) {
        return upload(&fitted);
    }
    if !matches!(texture.encoding, Encoding::Rgba8 | Encoding::Rgba16Float)
        && !BLOCKS_ON_GPU.load(Ordering::Relaxed)
    {
        return upload(&texture.decoded());
    }
    let cube = texture.faces.len() == 6;
    let size = Extent3d {
        width: texture.width,
        height: texture.height,
        depth_or_array_layers: if cube { 6 } else { 1 },
    };
    // Sampled as stored; the shader multiplies before converting.
    let format = match texture.encoding {
        Encoding::Rgba8 => TextureFormat::Rgba8Unorm,
        Encoding::Rgba16Float => TextureFormat::Rgba16Float,
        Encoding::Bc1 | Encoding::Bc1Holes => TextureFormat::Bc1RgbaUnorm,
        Encoding::Bc3 => TextureFormat::Bc3RgbaUnorm,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    // Layer-major: each face's whole mip chain, then the next face.
    image.data = Some(if cube {
        texture
            .faces
            .iter()
            .flatten()
            .map(Vec::as_slice)
            .collect::<Vec<_>>()
            .concat()
    } else {
        texture.mips.concat()
    });
    image.texture_descriptor.mip_level_count = texture.mips.len() as u32;
    let address = if cube || texture.facts.clamp {
        ImageAddressMode::ClampToEdge
    } else {
        ImageAddressMode::Repeat
    };
    if cube {
        image.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::Cube),
            ..default()
        });
    }
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        address_mode_w: address,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        // Anisotropic filtering keeps floors and walls sharp when the
        // camera sees them at a shallow angle (the options' Anisotropic
        // Filtering, 16x unless the player chose less).
        anisotropy_clamp: ANISOTROPY.load(Ordering::Relaxed),
        ..default()
    });
    image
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
    id: AssetId<OdysseyMaterial>,
    classic: OdysseyMaterial,
    enhanced: OdysseyMaterial,
    classic_flipbook: Option<(Vec<Handle<Image>>, f32)>,
    enhanced_flipbook: Option<(Vec<Handle<Image>>, f32)>,
    /// When `Some`, Enhanced mode uses the coverage-rescaled `(name, 1)` image
    /// variant while Classic uses `(name, 0)`. Stores optional fallback stock IR
    /// if the texture is not present in `SceneContent`.
    rescaled_diffuse: Option<(String, Option<Arc<TextureIr>>)>,
    /// It is water whose Classic and Enhanced looks differ.
    water: bool,
}

#[derive(Resource, Default)]
pub(crate) struct AnimatedMaterials {
    /// Diffuse UVs that scroll, with their direction.
    scrolling: Vec<(AssetId<OdysseyMaterial>, Vec2)>,
    /// Flip-books: each frame's image, and frames per second.
    flipbooks: Vec<(AssetId<OdysseyMaterial>, Vec<Handle<Image>>, f32)>,
    /// Materials rebuilt/swapped in place on lighting mode change.
    mode_swapped: Vec<ModeSwapped>,
}

impl AnimatedMaterials {
    /// Whether the area has water that Modern Water draws.
    pub(crate) fn has_modern_water(&self) -> bool {
        self.mode_swapped.iter().any(|swapped| swapped.water)
    }

    /// Takes over the scrolling materials and flip-books `spawner` met.
    pub fn adopt(&mut self, spawner: &mut Spawner) {
        let scrolling = spawner.scrolling.drain(..);
        self.scrolling
            .extend(scrolling.map(|(handle, dir)| (handle.id(), dir)));
        let flipbooks = spawner.flipbooks.drain(..);
        self.flipbooks
            .extend(flipbooks.map(|(handle, frames, fps)| (handle.id(), frames, fps)));
        let mode_swapped = spawner.mode_swapped.drain(..);
        self.mode_swapped.extend(mode_swapped);
    }

    /// `copy` of material `from` (a model's own, its clips keying it:
    /// `model_fx::own_materials`) scrolls and flips as `from` does.
    pub fn copied(&mut self, from: &Handle<OdysseyMaterial>, copy: &Handle<OdysseyMaterial>) {
        let scrolls = self.scrolling.iter().find(|(id, _)| *id == from.id());
        if let Some(&(_, dir)) = scrolls {
            self.scrolling.push((copy.id(), dir));
        }
        let flips = self.flipbooks.iter().find(|(id, ..)| *id == from.id());
        if let Some((_, frames, fps)) = flips.cloned() {
            self.flipbooks.push((copy.id(), frames, fps));
        }
        // The copy takes no `mode_swapped` entry. A lighting mode change
        // replaces a swapped material with `from`'s variant, which would undo
        // what made the copy (`faded_additive`, `show_look`).
    }

    /// Drops the entries of materials that are gone.
    fn prune(&mut self, materials: &Assets<OdysseyMaterial>) {
        self.scrolling.retain(|(id, _)| materials.contains(*id));
        self.flipbooks.retain(|(id, ..)| materials.contains(*id));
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

/// Every light in the scene, and the ones the shader gets now (`None`
/// until the scene's first are picked).
#[derive(Resource, Default)]
pub(crate) struct SceneLights {
    pub(crate) all: Vec<GpuLight>,
    /// The room each of `all` is in (`LoadedScene::rooms`). A placeable's
    /// light is in none.
    rooms: Vec<Option<usize>>,
    /// The lights of the shader's list now, in its order: their places in
    /// `all`, then past it the carried and fight lights' (`pick_lights`).
    pub(crate) active: Option<Vec<usize>>,
}

/// Lights that move with what carries them (a worn item's light,
/// `script_fx`), in Bevy world space, as of this frame: candidates beside
/// the scene's.
#[derive(Resource, Default, PartialEq)]
pub(crate) struct CarriedLights(pub Vec<GpuLight>);

/// The lights creatures' bodies carry, where their nodes stand and as
/// their clips key them (`own_fx`), in Bevy world space, as of this frame:
/// candidates beside the scene's.
#[derive(Resource, Default, PartialEq)]
pub(crate) struct BodyLights(pub Vec<GpuLight>);

/// The lit blades' lights (`draw_blades`), in Bevy world space, as of the
/// last frame drawn: a fight's lights (`LIGHT_COMBAT`), so a saber tints
/// the walls and floor about it in its colour.
#[derive(Resource, Default, PartialEq)]
pub(crate) struct BladeLights(pub Vec<GpuLight>);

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
    pub meshes: &'a mut Assets<Mesh>,
    pub materials: &'a mut Assets<OdysseyMaterial>,
    pub bindposes: &'a mut Assets<SkinnedMeshInverseBindposes>,
    /// Emitters' particle lists (`model_fx::Spray`).
    pub buffers: &'a mut Assets<ShaderBuffer>,
    pub sway: &'a mut crate::dangly::SwaySlots,
    /// Blades drawn as tubes (`saber_capsule`), and the box and materials
    /// they share.
    pub capsules: &'a mut Assets<crate::saber_capsule::CapsuleMaterial>,
    pub looks: &'a mut crate::saber_capsule::Looks,
}

/// The asset stores as a system takes them.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ModelAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<OdysseyMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    sway: ResMut<'w, crate::dangly::SwaySlots>,
    capsules: ResMut<'w, Assets<crate::saber_capsule::CapsuleMaterial>>,
    looks: ResMut<'w, crate::saber_capsule::Looks>,
}

impl ModelAssets<'_> {
    /// The images (for a `Spawner`'s textures) and the stores its models
    /// go to.
    pub fn split(&mut self) -> (&mut Assets<Image>, Stores<'_>) {
        (
            &mut self.images,
            Stores {
                meshes: &mut self.meshes,
                materials: &mut self.materials,
                bindposes: &mut self.bindposes,
                buffers: &mut self.buffers,
                sway: &mut self.sway,
                capsules: &mut self.capsules,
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
    node: usize,
    material: Handle<OdysseyMaterial>,
    usage: RenderAssetUsages,
    has_vertex_light: bool,
    positions: Vec<[f32; 3]>,
    normals: Option<Vec<[f32; 3]>>,
    uv1: Vec<[f32; 2]>,
    uv2: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    /// A shaped rock wall's tangents, which carry how far each corner is
    /// from the floor (`wall_shape::tangents`).
    tangents: Option<Vec<[f32; 4]>>,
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
            Encoding::Bc3 => fmt_odyssey::dxt::decode(data, width, height, true)?,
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

/// Fewest triangles `build_ray_tris` gives one thread, so a small mesh
/// stays on the calling thread.
const RAY_TRIS_SLICE: usize = 4096;

/// `work` done on every core over `items` cut in slices of at least `min`
/// items, the slices' results put back in their order. A job too small for
/// two slices runs on the calling thread alone.
fn on_cores<T: Sync, R: Send>(
    items: &[T],
    min: usize,
    work: impl Fn(&[T]) -> Vec<R> + Sync,
) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let slices = threads.min(items.len() / min.max(1)).max(1);
    if slices == 1 {
        return work(items);
    }
    let per = items.len().div_ceil(slices);
    let work = &work;
    std::thread::scope(|scope| {
        let running: Vec<_> = items
            .chunks(per)
            .map(|slice| scope.spawn(move || work(slice)))
            .collect();
        running
            .into_iter()
            .flat_map(|thread| {
                thread
                    .join()
                    .expect("a thread of the scene's spawn panicked")
            })
            .collect()
    })
}

/// Builds per-triangle local-space surface metadata (`RayTriLocal`) for a
/// room mesh part. Each triangle's record depends on that triangle alone, so
/// the triangles are worked on every core (`on_cores`).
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
    on_cores(indices.as_chunks::<3>().0, RAY_TRIS_SLICE, |triangles| {
        ray_tris_of(
            positions,
            uv1,
            triangles,
            xform,
            tex,
            (self_illum, diffuse),
            lamp_texels,
        )
    })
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
pub(crate) fn node_rest_transforms(nodes: &[asset_odyssey::model::NodeIr]) -> Vec<Mat4> {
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
    let mut buffers: Vec<&[u8]> = Vec::new();
    for (id, attr) in [
        (0u8, Mesh::ATTRIBUTE_POSITION),
        (1u8, Mesh::ATTRIBUTE_NORMAL),
        (2u8, Mesh::ATTRIBUTE_UV_0),
        (3u8, Mesh::ATTRIBUTE_UV_1),
        (4u8, Mesh::ATTRIBUTE_COLOR),
        (5u8, Mesh::ATTRIBUTE_JOINT_INDEX),
        (6u8, Mesh::ATTRIBUTE_JOINT_WEIGHT),
    ] {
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
            buffers.push(bytes);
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
            buffers.push(bytes);
        }
    }
    hash_buffers(&mut hasher, &buffers);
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

/// Feeds the contents of `buffers` to `hasher`. When they hold more than
/// two pieces of `HASH_PIECE` bytes, each buffer is cut in pieces, the
/// pieces are hashed on every core, and their hashes are fed in their
/// order. The cut depends only on the buffers' lengths, which the key holds
/// before them, so equal meshes still get equal keys. A room of baked rock
/// walls holds tens of megabytes of mesh data.
fn hash_buffers(hasher: &mut blake3::Hasher, buffers: &[&[u8]]) {
    let total: usize = buffers.iter().map(|buffer| buffer.len()).sum();
    if total <= 2 * HASH_PIECE {
        for buffer in buffers {
            hasher.update(buffer);
        }
        return;
    }
    let pieces: Vec<&[u8]> = (buffers.iter())
        .flat_map(|buffer| buffer.chunks(HASH_PIECE))
        .collect();
    let hashes = on_cores(&pieces, 1, |pieces| {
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
    let has_tangents = parts.iter().all(|p| p.tangents.is_some());
    let mut tangents = has_tangents.then(|| Vec::with_capacity(total_verts));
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
        if let (Some(dst), Some(src)) = (&mut tangents, &p.tangents) {
            dst.extend(src.iter().map(|t| {
                let v = m.transform_vector3(Vec3::new(t[0], t[1], t[2]));
                [v.x, v.y, v.z, t[3]]
            }));
        }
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
    if let Some(tangents) = tangents {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    }
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// A rock wall's tangents, whose W carries how far each corner is from the
/// floor (`wall_shape::tangents`).
type WallTangents = Vec<[f32; 4]>;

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
    /// True when `irs` belongs to `SceneContent` (area meshes can look up stock
    /// textures in `SceneContent` lazily instead of storing a fallback `Arc`).
    in_scene_textures: bool,
    /// The cut-out textures' images with rescaled mips (`Cutouts`).
    cutouts: Cutouts<'t>,
    /// Decoded `<= 64 px` diffuse mips cached per spawn for building `RayTriSurface`.
    small_tex: BTreeMap<&'t str, Option<SmallTex>>,
    /// The stored lightmaps that baked ones replace in `irs`
    /// (`LoadedScene::stored_lightmaps`). Empty but for an area's scene.
    stored: &'t BTreeMap<String, TextureIr>,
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
    pub vertex_light: Option<std::sync::Arc<crate::placeable_light::BakedPlaceable>>,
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
    rest_box: Option<(Vec3, Vec3)>,
    /// The glow maps, height maps and paint coats of its materials.
    pub(crate) maps: crate::material_maps::AreaMaps,
    /// Its area's look file, when it has one: the materials take its
    /// weather (`weather_of`).
    pub(crate) look: Option<Arc<crate::look_file::Look>>,
    /// The area's remaster data, whose rooms and models may be replaced
    /// (`replacement`). None draws every model as it is.
    pub(crate) area_data: Option<Arc<crate::area_data::AreaData>>,
    /// The textures whose room faces the area's ground takes over
    /// (`ground::Ground::textures`). Empty without a ground file.
    pub(crate) ground: Vec<String>,
    /// The textures whose room faces the rock walls take over
    /// (`surface_walls::Rock::textures`). Empty without a rock.
    pub(crate) walls: Vec<String>,
    /// The rock walls' real relief, from the area's bake (`wall_bake`),
    /// when the rock asks for it.
    pub(crate) wall_shapes: Option<std::sync::Arc<crate::wall_bake::WallShapes>>,
}

/// The images an area's textures were uploaded as, by texture name. Every
/// creature, placeable, weapon, change of clothes, visual effect and
/// blaster bolt spawned in the area takes an image that is still loaded
/// from here, so the GPU holds one copy of each texture however many of
/// them use it. Without it, each of them uploaded its own copy of every
/// texture it uses: eight mining droids held eight copies of the droid's
/// textures, and a card with 4 GB of memory ran out of it in a fight on
/// Peragus. It names images by
/// their ids alone, so an image no mesh uses any more is still let go; the
/// next character that needs it uploads it again. A new area starts with an
/// empty one, since another module may ship a texture of the same name.
#[derive(Default)]
pub struct SharedImages {
    /// Each image by its texture's name, its variant (`0` for the stock
    /// texture, `1` for the cut-out one with rescaled mips) and its frame
    /// (`0` for the texture itself, `n` for flip-book frame `n - 1`).
    images: std::sync::Mutex<BTreeMap<ImageKey, AssetId<Image>>>,
    /// One copy of each stock texture that a cut-out material keeps for a
    /// change of lighting mode (`ModeSwapped::rescaled_diffuse`).
    textures: std::sync::Mutex<BTreeMap<String, std::sync::Weak<TextureIr>>>,
    /// Cut-out images that spawns reserved and a material uses. The
    /// `build_cutouts` system builds them before the frame is drawn.
    cutout_jobs: std::sync::Mutex<Vec<(Arc<TextureIr>, VariantImages)>>,
    /// The area's look of the maps and its prepared height maps
    /// (`material_maps::AreaMaps::of_area`). Everything spawned in the area
    /// later draws its maps with them too.
    maps: std::sync::Mutex<crate::material_maps::AreaMaps>,
    /// The area's look file. Everything spawned in the area later takes its
    /// weather too.
    look: std::sync::Mutex<Option<Arc<crate::look_file::Look>>>,
    /// The area's remaster data. Everything spawned in the area later is
    /// drawn with its replacements too (`replacement`).
    area_data: std::sync::Mutex<Option<Arc<crate::area_data::AreaData>>>,
}

/// A texture's name, its variant and its frame (`SharedImages::images`).
type ImageKey = (String, u8, u16);

/// A texture's image and, for a flip-book, each frame's image and the rate.
type VariantImages = (Handle<Image>, Option<(Vec<Handle<Image>>, f32)>);

impl SharedImages {
    /// Puts `texture` in the place of the stock image uploaded as `name`,
    /// so every mesh drawn with that image shows the new one. False when no
    /// image of that name is loaded.
    pub fn replace(&self, name: &str, texture: &TextureIr, images: &mut Assets<Image>) -> bool {
        let Some(id) = self.known().get(&(name.to_string(), 0, 0)).copied() else {
            return false;
        };
        if images.get_strong_handle(id).is_none() {
            return false;
        }
        let _ = images.insert(id, material_image(texture));
        true
    }

    /// The stock (`variant = 0`) image of texture `name`: the one uploaded before when it is
    /// still loaded, else `texture` uploaded now.
    fn image(&self, name: &str, texture: &TextureIr, images: &mut Assets<Image>) -> Handle<Image> {
        self.image_variant(name, 0, || Cow::Borrowed(texture), images)
    }

    /// The image of texture `name` in `variant`. It is the image uploaded before when that one
    /// is still loaded. Otherwise `build` makes the texture and it is uploaded now.
    pub(crate) fn image_variant<'a>(
        &self,
        name: &str,
        variant: u8,
        build: impl FnOnce() -> Cow<'a, TextureIr>,
        images: &mut Assets<Image>,
    ) -> Handle<Image> {
        let key = (name.to_string(), variant, 0);
        if let Some(handle) = self.loaded(&key, images) {
            return handle;
        }
        let handle = images.add(material_image(&build()));
        self.remember(key, handle.id());
        handle
    }

    fn known(&self) -> std::sync::MutexGuard<'_, BTreeMap<ImageKey, AssetId<Image>>> {
        self.images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The image of `key` when it is still loaded.
    fn loaded(&self, key: &ImageKey, images: &mut Assets<Image>) -> Option<Handle<Image>> {
        let id = *self.known().get(key)?;
        images.get_strong_handle(id)
    }

    fn remember(&self, key: ImageKey, id: AssetId<Image>) {
        self.known().insert(key, id);
    }

    /// One shared copy of the stock texture `name`. Every material that keeps it holds the same
    /// copy, and the copy goes when the last of them does.
    fn texture(&self, name: &str, texture: &TextureIr) -> Arc<TextureIr> {
        let mut known = self
            .textures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(kept) = known.get(name).and_then(std::sync::Weak::upgrade) {
            return kept;
        }
        let kept = Arc::new(texture.clone());
        known.insert(name.to_string(), Arc::downgrade(&kept));
        kept
    }

    fn queue_cutout(&self, texture: Arc<TextureIr>, handles: VariantImages) {
        self.cutout_jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((texture, handles));
    }
}

/// A flip-book texture's frame count and rate, as `flipbook_images` reads
/// them. None for a texture of one frame.
fn flipbook_rate(texture: &TextureIr) -> Option<(usize, f32)> {
    let (_, fps) = texture.facts.cycle?;
    (texture.frame_mips.len() > 1 && fps > 0.0).then_some((texture.frame_mips.len(), fps))
}

/// The images of texture `name` in `variant`, and of its flip-book frames.
/// Each one still loaded in `shared` is taken from there. Each other one is
/// only reserved, and the second value is true. `fill_variant` builds those.
fn reserve_variant(
    shared: Option<&SharedImages>,
    (name, texture): (&str, &TextureIr),
    variant: u8,
    images: &mut Assets<Image>,
) -> (VariantImages, bool) {
    let mut pending = false;
    let mut take = |frame: u16| {
        let key = (name.to_string(), variant, frame);
        if let Some(handle) = shared.and_then(|shared| shared.loaded(&key, images)) {
            return handle;
        }
        pending = true;
        let handle = images.reserve_handle();
        if let Some(shared) = shared {
            shared.remember(key, handle.id());
        }
        handle
    };
    let base = take(0);
    let frames = flipbook_rate(texture)
        .map(|(count, fps)| ((1..=count as u16).map(&mut take).collect(), fps));
    ((base, frames), pending)
}

/// Uploads `texture` into each image of `handles` that is not loaded yet.
/// With `rescale`, the texture's mips are rescaled for cut-outs first
/// (`rescaled_cutout_ir`). Nothing is rescaled when every image is loaded.
fn fill_variant(
    texture: &TextureIr,
    rescale: bool,
    (base, frames): &VariantImages,
    images: &mut Assets<Image>,
) {
    let frames = frames
        .as_ref()
        .map_or(&[][..], |(frames, _)| frames.as_slice());
    if images.contains(base.id()) && frames.iter().all(|frame| images.contains(frame.id())) {
        return;
    }
    let texture = match rescale {
        true => Cow::Owned(rescaled_cutout_ir(texture, material::PUNCH_THROUGH_CUT)),
        false => Cow::Borrowed(texture),
    };
    if !images.contains(base.id()) {
        let _ = images.insert(base.id(), material_image(&texture));
    }
    for (frame, mips) in frames.iter().zip(&texture.frame_mips) {
        if !images.contains(frame.id()) {
            let _ = images.insert(frame.id(), frame_image(&texture, mips));
        }
    }
}

/// Builds the cut-out images that spawns of this frame reserved and use
/// (`Cutouts::use_texture`), before the frame is drawn.
fn build_cutouts(scene: Option<Res<SceneContent>>, mut images: ResMut<Assets<Image>>) {
    let Some(scene) = scene else { return };
    let jobs = std::mem::take(
        &mut *scene
            .0
            .images
            .cutout_jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    for (texture, handles) in jobs {
        fill_variant(&texture, true, &handles, &mut images);
    }
}

/// No stored lightmap, for a scene that shows no bake.
static NO_STORED: BTreeMap<String, TextureIr> = BTreeMap::new();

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

/// A copy of `texture` whose mip levels' alpha is scaled up (by at most 2.5
/// times) so each level keeps the first level's coverage at the alpha test
/// `cut`.
pub(crate) fn rescaled_cutout_ir(texture: &TextureIr, cut: f32) -> TextureIr {
    let mut rescaled = texture.clone();
    rescaled.rescale_alpha_mips_for_coverage(cut, 2.5);
    rescaled
}

/// The weather a material of the area takes (`material::WeatherParams`),
/// or none in an area without a look file. A room's floor takes the
/// puddles. A room's surface, or one with a `_rm` map, gets wet. Water
/// takes neither.
fn weather_of(
    look: Option<&crate::look_file::AreaLook>,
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
    /// Images for `textures` (each flip-book's frames too).
    pub fn new(
        textures: &'t BTreeMap<String, TextureIr>,
        area: AreaLight,
        images: &mut Assets<Image>,
    ) -> Spawner<'t> {
        let handles = textures
            .iter()
            .map(|(name, texture)| (name.as_str(), images.add(material_image(texture))))
            .collect();
        Self::with_images(textures, handles, area, images, None)
    }

    /// `new`, taking each texture's image from the area's `shared` images
    /// when one of that name is still loaded.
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
        let mut spawner = Self::with_images(textures, handles, area, images, Some(shared));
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
        spawner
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
        let enhanced = crate::rolloff::enhanced_in_shaders();
        let mut spawner = Spawner {
            textures: handles,
            irs: textures,
            shared,
            default_envmap: None,
            in_scene_textures: false,
            cutouts: Cutouts::default(),
            small_tex: BTreeMap::new(),
            stored: &NO_STORED,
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
            merge_prop: false,
            room_referenced: false,
            stunt_nodes: std::collections::HashSet::new(),
            mesh_cache: std::collections::HashMap::new(),
            rest_box: None,
            maps: crate::material_maps::AreaMaps::default(),
            look: None,
            area_data: None,
            ground: Vec::new(),
            walls: Vec::new(),
            wall_shapes: None,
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
    pub(crate) fn prepare_enhanced(&mut self, enhanced: bool, images: &mut Assets<Image>) {
        self.enhanced = enhanced;
        if !enhanced || !material::alpha_mip_coverage_enabled() {
            self.cutouts = Cutouts::default();
            return;
        }
        for (name, texture) in self.irs {
            let candidate = texture.facts.blending
                == asset_odyssey::texture::Blending::PunchThrough
                || (material::binary_cutout_enabled() && texture.facts.binary_alpha);
            if !candidate
                || !texture.can_rescale_alpha_mips()
                || self.cutouts.images.contains_key(name.as_str())
            {
                continue;
            }
            let (handles, pending) = reserve_variant(self.shared, (name, texture), 1, images);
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
        if cacheable && material::share_meshes_enabled() {
            let key = mesh_cache_key(&mesh, usage, whole_skin, split_head);
            if let Some((handle, culled)) = self.mesh_cache.get(&key) {
                self.tally.mesh_cache_hits += 1;
                return (handle.clone(), *culled);
            }
            let culled = if whole_skin {
                mesh.generate_skinned_mesh_bounds().is_ok()
            } else {
                false
            };
            let handle = stores.meshes.add(mesh);
            self.mesh_cache.insert(key, (handle.clone(), culled));
            (handle, culled)
        } else {
            let culled = if whole_skin {
                mesh.generate_skinned_mesh_bounds().is_ok()
            } else {
                false
            };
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
        self.rest_box = (placed.ir.meshes.iter().any(|mesh| mesh.skin.is_some())
            && !crate::fixed_bounds::root_bone_nodes(&placed.ir).is_empty())
        .then(|| local_bounds(placed))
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
        let room_merge = is_room && self.room.is_some() && material::merge_rooms_enabled();
        let prop_merge = !is_room
            && self.merge_prop
            && !self.bakes
            && placed.hook.is_none()
            && placed.ir.supermodel.is_none()
            && !material::is_weapon_model(&placed.ir.name)
            && material::merge_props_enabled()
            && !placed.ir.meshes.iter().any(|mesh| mesh.skin.is_some());
        let prune_nodes = is_room
            && self.room.is_some()
            && !self.room_referenced
            && material::prune_room_nodes_enabled()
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
                    commands
                        .spawn((
                            Transform::from_translation(Vec3::from_array(node.translation))
                                .with_rotation(Quat::from_xyzw(x, y, z, w)),
                            Visibility::default(),
                        ))
                        .id()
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
            index,
            nodes: nodes.clone(),
        });
        if let Some(bones) = self
            .rest_box
            .and_then(|rest| crate::fixed_bounds::root_bones(&placed.ir, &nodes, rest))
        {
            commands.entity(model_root).insert(bones);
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
        // only. A room whose replacement gives its meshes new lightmaps is
        // drawn replaced only under a bake, the one thing that can light
        // them.
        let replaced = self.area_data.as_deref().and_then(|area_data| {
            let drawn = crate::replacement::draw_meshes(area_data, &placed.ir, is_room)?;
            (!is_room
                || self.area.baked
                || crate::replacement::new_lightmaps(&placed.ir, &drawn).is_empty())
            .then_some(drawn)
        });
        let draw: &[asset_odyssey::model::MeshIr] = replaced
            .as_deref()
            .map_or(&placed.ir.meshes, |meshes| meshes.as_slice());
        let mut room_flat_light = if is_room && self.area.baked && !self.area.dark_unlit {
            crate::room_flat_light::light(&placed.ir, draw, self.irs)
        } else {
            Vec::new()
        };
        for (part_index, part) in draw.iter().enumerate() {
            // The mesh's baked light, where the bake gave every vertex one.
            // The bake lit the mesh with its long triangles split
            // (`placeable_light::subdivide`), and the game draws it so.
            let light = (self.vertex_light.as_ref())
                .and_then(|light| light.meshes.get(part_index)?.clone())
                .filter(|_| !is_room);
            let divided = light
                .as_ref()
                .map(|_| crate::placeable_light::subdivide(part));
            let light = light.filter(|light| {
                divided
                    .as_ref()
                    .is_some_and(|divided| light.len() == divided.positions.len())
            });
            let part = match (&light, &divided) {
                (Some(_), Some(divided)) => divided,
                _ => part,
            };
            // A rock wall with real relief is drawn as its bake shaped it,
            // unless it carries a light per corner, which is the old
            // corners'. Either way it carries how far each corner is from
            // the floor, for the blend of its foot into the soil.
            let flat_lit = room_flat_light.get(part_index).is_some_and(Option::is_some);
            let walls = is_room
                .then_some(self.wall_shapes.as_deref())
                .flatten()
                .filter(|shapes| shapes.shapes(part));
            let to_game = || {
                placement(placed)
                    * rest_xforms
                        .get(part.node)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY)
            };
            let shaped = walls
                .filter(|_| light.is_none() && !flat_lit)
                .and_then(|shapes| shapes.shaped(part, to_game()));
            let contact = match &shaped {
                Some((_, tangents)) => Some(tangents.clone()),
                None => walls.and_then(|shapes| shapes.kept(part, to_game())),
            };
            let part = shaped.as_ref().map_or(part, |(mesh, _)| mesh);
            let light = light.or_else(|| room_flat_light.get_mut(part_index)?.take());
            let merge = (room_merge || prop_merge).then(|| StaticMerge {
                part_index,
                dynamic: &dyn_nodes,
                rest: &rest_xforms,
                room: room_merge,
                buckets: &mut pending_merges,
            });
            for (entity, mesh, material, skinned) in self.mesh(
                commands,
                stores,
                (placed, part, is_room),
                (model_root, &nodes, &rest_xforms),
                (light, contact),
                merge,
            ) {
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
            let merged = merge_static_parts(&bucket, &rest_xforms);
            let (mesh, _) =
                self.add_cached_mesh(stores, merged, first.usage, false, false, cacheable);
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
            if let Some(room) = self.room {
                commands.entity(child).insert(room_tag(room));
                if key.ray_room {
                    commands
                        .entity(child)
                        .insert(crate::ray_structures::RayRoom(room));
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
                commands.entity(child).insert(crate::light_probes::Unowned);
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
        if self.bakes && self.owner.is_some() && self.area.shadowed {
            crate::shadow_tiles::bake(
                commands,
                (&mut *stores.meshes, &*stores.materials),
                (&placed.ir, &nodes, model_root),
                &parts,
            );
        }
        (model_root, nodes)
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
        (specs, hilt): (&[crate::viewer::BladeSpec], impl Fn(usize) -> Entity),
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
        (placed, part, is_room): (&Placed, &asset_odyssey::model::MeshIr, bool),
        (model_root, nodes, rest_xforms): (Entity, &[Entity], &[Mat4]),
        (light, contact): (Option<Vec<[f32; 3]>>, Option<WallTangents>),
        merge: Option<StaticMerge>,
    ) -> Vec<(Entity, AssetId<Mesh>, Handle<OdysseyMaterial>, bool)> {
        let tally = &mut self.tally;
        let textures = &self.textures;
        let usage = mesh_usage(placed, part, self.bakes);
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
        if !material::mesh_drawn(
            (is_room, part.shadow),
            (part.texture.is_some(), texture.is_some()),
            (part.lightmap.is_some(), lightmap_loaded),
        ) {
            tally.hidden += 1;
            return Vec::new();
        }
        let facts_of = |name: Option<&str>| self.irs.get(name?).map(|texture| &texture.facts);
        // The object's own env map (a creature's body and head,
        // `creature::EnvMap`) is drawn as one its diffuse's TXI names, where
        // that names none: KOTOR's executable draws a mesh env-mapped when
        // its texture or its object has one, the texture's alpha then the
        // env map's mask. An all-transparent texture (`all_transparent`)
        // keeps no fallback env map so invisible creature models stay hidden
        // even in areas with a `DefaultEnvMap`.
        let own = (facts_of(part.texture.as_deref()))
            .filter(|facts| facts.envmap.is_none() && !facts.all_transparent)
            .zip(
                crate::viewer::WornEnvMap::name(placed.envmap.as_ref())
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
        let shore_water = material::is_shore_water(part.texture.as_deref(), diffuse);
        let surface_at = |alpha: f32, enhanced: bool, fading: bool| {
            let base = material::weapon_surface(
                material::surface_for_lighting(
                    (part.transparency_hint, part.skin.is_some()),
                    alpha,
                    (diffuse, &facts),
                    enhanced,
                ),
                &facts,
                material::is_weapon_model(&placed.ir.name),
            );
            let worn = material::worn_surface(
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
            material::water_for_lighting(diffuse, enhanced)
                .filter(|_| {
                    let envmap = diffuse.and_then(|facts| facts.envmap.as_deref());
                    envmap
                        .and_then(|name| self.irs.get(name))
                        .is_some_and(|texture| texture.faces.len() == 6)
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
        // say nothing is drawn from both sides.
        let culled = !facts.iter().all(|facts| facts.decal || facts.two_sided);
        // A model hung under a room's reference node (a palm tree, a shrub,
        // a vine) is an object of its own in the games, lit as a placeable
        // is lit: by the area's ambient light and its lamps.
        // A mesh without a lightmap under the room's own animated node is an
        // object too. That node is the child named after the room's model
        // with an "a" added, and a room's palm trees and fountain water hang
        // under it.
        let lit_as_object =
            part.referenced || (lightmap.is_none() && placed.ir.in_room_object(part));
        let hung = is_room && lit_as_object;
        // A room's own mesh without a lightmap that has a self-illumination
        // is lit as the games light their rooms (`Lighting::room_flat`).
        let room_flat = self.room.is_some() && !lit_as_object && lightmap.is_none();
        // Under the fitted lights' trial a room's lamp that the files do
        // not set to glow glows by how lit its stored lightmap shows it.
        let switched = if is_room {
            crate::fitted_lights::switched_on(part, self.area.fitted, || {
                let name = part.lightmap.as_deref()?;
                crate::viewer::stored_or_drawn(self.stored, self.irs, name).cloned()
            })
        } else {
            0.0
        };
        let own_glow = material::decal_glow(part.self_illum, diffuse);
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
        let flat_lit = is_room && light.is_some();
        let lighting = Lighting {
            self_illum: if switched > 0.0 {
                [switched * crate::fitted_lights::SWITCHED_GLOW; 3]
            } else if flat_lit {
                [0.0; 3]
            } else {
                own_glow
            },
            ambient: part.ambient,
            diffuse: part.diffuse,
            alpha: part.alpha,
            // A room is static, and so is a room's own mesh without a
            // lightmap. A model hung under it moves as an object would.
            is_static: (placed.is_static && !hung) || room_flat,
            // A room's untextured mesh is lit in its material's colours, as
            // the executable's flat path lights it. Drawn unlit as the rest
            // of a room, it would show plain white.
            is_room: is_room && !hung && !facts.is_empty(),
            room_flat,
            fogged: placed.ir.affected_by_fog,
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
        let sphere = envmap.is_some_and(|(_, texture)| texture.faces.len() != 6);
        let envmap = envmap.map(|(name, _)| name.as_str());
        let kind = match (envmap_name, sphere) {
            (None, _) => None,
            (Some(_), _) if envmap.is_none() => Some("missing"),
            (Some(_), true) => Some("sphere"),
            (Some(_), false) => Some("cube"),
        };
        if let Some(kind) = kind {
            *tally.envmaps.entry(kind).or_insert(0) += 1;
        }
        *tally.surfaces.entry(surface.name()).or_insert(0) += 1;
        if surface == Surface::Additive && part.transparency_hint == 0 {
            tally.additive_without_hint += 1;
        }
        let area = self.area;
        // A mesh with baked light draws with a material of its own, which
        // reads the light from its vertex colours.
        let mut bits = lighting.bits();
        bits[10] |= u32::from(light.is_some()) << 4;
        // A prop's glow that stands in for the room's light
        // (`Placed::room_glow`) takes a material of its own too.
        bits[10] |= u32::from(placed.room_glow) << 6;
        let enhanced_cutout_can_rescale = enhanced_surface == Surface::Cutout
            && material::alpha_mip_coverage_enabled()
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
                let opaque = texture
                    .and_then(|name| self.irs.get(name))
                    .is_some_and(|texture| !texture.facts.alpha);
                let made_with = |surface: Surface,
                                 water_opt: Option<(f32, Option<&str>)>,
                                 enhanced: bool| {
                    let linear_lightmap = lightmap
                        .and_then(|name| self.irs.get(name))
                        .is_some_and(|texture| texture.encoding == Encoding::Rgba16Float);
                    let (bump_handle, bump_is_normal, bump_scale) = if water_opt.is_none() {
                        let scale = diffuse.and_then(|facts| facts.bump_scale);
                        if let Some((normal_handle, normal_ir)) = texture.and_then(|name| {
                            let companion = crate::material_maps::companion_key(name, "_n");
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
                            let companion = crate::material_maps::companion_key(name, "_rm");
                            textures.get(companion.as_str()).cloned()
                        })
                    } else {
                        None
                    };
                    let dir_handle = lightmap.and_then(|name| {
                        let companion = format!("{name}{}", crate::viewer::DIR_LIGHTMAP_SUFFIX);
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
                        || material::is_opaque_water(texture, diffuse)
                        || material::is_shore_water(texture, diffuse);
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
                    let diffuse_handle = if enhanced && surface == Surface::Cutout {
                        cutout_diffuse.clone().or_else(|| handle(texture))
                    } else {
                        handle(texture)
                    };
                    OdysseyMaterial::new(
                        Vec4::ONE,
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
                        crate::look_file::Look::area(self.look.as_deref()),
                        is_room,
                        water_opt.is_none(),
                        rm_handle.is_some(),
                    ))
                    .pbr_rm(rm_handle)
                    .ground(is_room && texture.is_some_and(|t| self.ground.iter().any(|g| g == t)))
                    .wall(is_room && texture.is_some_and(|t| self.walls.iter().any(|g| g == t)))
                    .maps(maps)
                    .dir_lightmap(dir_handle)
                    .water_if(water_opt.map(|(alpha, bump)| (handle(bump), alpha)))
                    .opaque_water(
                        water_opt.is_none() && material::is_opaque_water(texture, diffuse),
                    )
                    .shore_water(water_opt.is_none() && material::is_shore_water(texture, diffuse))
                    .lamp_texels(switched > 0.0)
                    .vertex_light(light.is_some())
                    .room_glow(placed.room_glow)
                    .culled(culled)
                    .ranked(match (is_room, surface) {
                        (true, Surface::OpaqueAlpha) => texture
                            .and_then(|name| self.irs.get(name))
                            .map_or(0.0, |texture| 1.0 - texture.sort_key().clamp(0.0, 1.0)),
                        (false, Surface::OpaqueAlpha) => crate::material::OBJECTS_RANK,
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
        let skinned = part.skin.as_ref().filter(|skin| {
            skin.vertex_joints.len() == part.positions.len()
                && skin.vertex_weights.len() == part.positions.len()
        });
        if let Some(merge) = merge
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
                let cell_m = material::merge_cell_meters();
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
                    tangents: contact.clone(),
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
                    let child = commands
                        .spawn((
                            Mesh3d(stores.meshes.add(mesh)),
                            MeshMaterial3d(material.clone()),
                            local_xform,
                        ))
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
            .then(|| crate::first_person::split_mixed_head_mesh(&placed.ir, part))
            .flatten();
        let mut base_mesh = odyssey_mesh(part, usage, lightmap.is_some(), None);
        if let Some(tangents) = &contact {
            base_mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents.clone());
        }
        if let Some(light) = &light {
            let colours: Vec<[f32; 4]> = light.iter().map(|[r, g, b]| [*r, *g, *b, 1.0]).collect();
            base_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
            tally.vertex_lit += 1;
        }
        let mut whole_skin = false;
        if let Some(skin) = skinned {
            base_mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(skin.vertex_joints.clone()),
            );
            base_mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, skin.vertex_weights.clone());
            whole_skin = skin
                .vertex_weights
                .iter()
                .all(|w| (w.iter().sum::<f32>() - 1.0).abs() < WHOLE_WEIGHT);
            tally.skinned_meshes += 1;
            let unweighted = skin
                .vertex_weights
                .iter()
                .filter(|w| w.iter().sum::<f32>() < 0.5)
                .count();
            if unweighted > 0 {
                tally.unweighted_skins.push(format!(
                    "{}/{}: {unweighted} of {}",
                    placed.ir.name,
                    placed.ir.nodes[part.node].name,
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
            let mut slotted = part
                .dangly
                .as_ref()
                .filter(|_| skinned.is_none())
                .and_then(|_| crate::dangly::slot(&mut mesh, stores.sway));
            let (mesh, culled) = self.add_cached_mesh(
                stores,
                mesh,
                usage,
                whole_skin,
                is_split_head,
                cacheable_base && slotted.is_none(),
            );
            if let Some(slotted) = &mut slotted {
                stores.sway.hold(mesh.id(), slotted);
            }
            let spawned = (mesh.id(), material.clone());
            let (parent_entity, local_xform) =
                node_parent(model_root, nodes, rest_xforms, part.node);
            let child = commands
                .spawn((Mesh3d(mesh), MeshMaterial3d(material.clone()), local_xform))
                .id();
            if is_split_head {
                commands
                    .entity(child)
                    .insert(crate::first_person::SplitHeadMesh);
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
                commands.entity(child).insert(crate::light_probes::Unowned);
            }
            if let Some(dangly) = &part.dangly {
                if let Some(slotted) = slotted {
                    commands
                        .entity(child)
                        .insert(crate::dangly::Dangly::new(dangly, slotted));
                }
                if skinned.is_none()
                    && let Some(bounds) = crate::fixed_bounds::dangly(part)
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
                let node_world = to_mat4(&placed.ir.nodes[part.node].world);
                match self.rest_box.filter(|_| culled) {
                    Some(rest) => {
                        let fixed_box = crate::fixed_bounds::skinned(rest, node_world);
                        commands.entity(child).insert((
                            fixed_box,
                            crate::fixed_bounds::FixedBox(fixed_box),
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
    /// mesh (its glows added), lit as `shipped_lighting` says, its
    /// flip-book cycling. `None` when its texture did not load.
    fn shipped_material(
        &mut self,
        stores: &mut Stores,
        part: &asset_odyssey::model::MeshIr,
    ) -> Option<Handle<OdysseyMaterial>> {
        let (name, image) = self.textures.get_key_value(part.texture.as_deref()?)?;
        let facts = &self.irs.get(*name)?.facts;
        let made = shipped_odyssey_material(Some(image.clone()), part, facts, &self.area);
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
        (index, spec): (usize, &crate::viewer::BladeSpec),
        hilt: Entity,
    ) {
        let mut parts = Vec::new();
        let mut shipped = Vec::new();
        if !spec.trail_only {
            for part in &spec.meshes {
                let Some(material) = self.shipped_material(stores, part) else {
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
            .and_then(|name| crate::weapons::own_colour(name, self.irs.get(name)?));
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
            let assets = (
                &mut *stores.meshes,
                &mut *stores.buffers,
                &mut *stores.materials,
            );
            QuadList::new(made, coloured, assets)
        };
        let glow = list(material(&spec.glow, true, BLADE_GLOW), false);
        let core = list(material(&spec.core, true, BLADE_CORE_GLOW), false);
        let trail_quads = list(material(&spec.trail_texture, false, 1.0), true);
        let trail_core_name = crate::viewer_ja::second_stage(&spec.trail_texture);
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
        let (origin, dir) = (Vec3::from_array(spec.origin), Vec3::from_array(spec.dir));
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
                            crate::legacy_blend::DynamicLegacyBounds::Empty,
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
                                Transform::IDENTITY,
                                Visibility::Hidden,
                                UNIT_BOX,
                                bevy::camera::visibility::NoAutoAabb,
                                crate::legacy_blend::DynamicLegacyBounds::Empty,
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
                            crate::legacy_blend::DynamicLegacyBounds::Empty,
                        ))
                        .id();
                    trail_entities.push(id);
                }
            })
            .id();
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
            reach: spec.reach,
            capsule: capsule_parts,
        });
    }
}

/// Blades whose weapons were put away (`armory`), by their index in
/// `LiveBlades`: despawned with their meshes before the blades are drawn.
#[derive(Resource, Default)]
pub struct RetiredBlades(pub Vec<usize>);

fn retire_blades(
    mut retired: ResMut<RetiredBlades>,
    blades: Query<(Entity, &Blade)>,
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

/// The current area's sRGB fog colour (black when the area has no fog),
/// stored so `rolloff` can adjust `ClearColor` between gamma and linear
/// space when `LightingMode` or `Msaa` changes.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub(crate) struct AreaFogColor(pub [f32; 3]);

/// Builds and uploads the shoreline/cliff signed-distance field (`WATER_SDF`)
/// for the loaded scene so modern ocean water can render shoaling waves and foam.
fn update_water_sdf(
    scene: Option<Res<SceneContent>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(scene) = scene else { return };
    let (sdf_img, params) = match &scene.0.water_sdf {
        Some((img, params)) => (img.clone(), *params),
        None => crate::water_sdf::build_area_water_sdf(&scene.0),
    };
    let _ = images.insert(&crate::water_sdf::WATER_SDF, sdf_img);
    if let Some(mut buf) = buffers.get_mut(&crate::water_sdf::WATER_SDF_PARAMS) {
        crate::shader_data::set(&mut buf, &params);
    }
}

/// The world is cleared to its area's fog colour, black where it has none,
/// as KOTOR sets its clear colour with the fog's: what no room draws (a
/// room the VIS leaves out beyond an open door, a gap in a wall) shows as
/// the far fog does.
fn clear_to_fog(scene: Res<SceneContent>, mut commands: Commands) {
    let mut rgb = scene.0.fog.as_ref().map_or([0.0; 3], |fog| fog.color);
    // An area's look file may set its own fog colour.
    if let Some(colour) =
        crate::look_file::Look::area(scene.0.look.as_deref()).and_then(|look| look.fog_color)
    {
        rgb = colour;
    }
    commands.insert_resource(AreaFogColor(rgb));
    commands.insert_resource(ClearColor(Color::srgb(rgb[0], rgb[1], rgb[2])));
}

/// How many times `spawn_scene` spawned a scene since the run started.
static SPAWNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many times a scene was spawned since the run started: after a draw,
/// or again from the loaded scene (`redo`).
pub fn spawns() -> u64 {
    SPAWNS.load(std::sync::atomic::Ordering::Relaxed)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_scene(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    old: Query<Entity, With<SceneEntity>>,
    (mut culling, mut queries): (ResMut<Culling>, ResMut<crate::room_queries::RoomQueries>),
    mut assets: ModelAssets,
    mut refractions: ResMut<Assets<crate::scene_fx::RefractionMaterial>>,
    mut facts: ResMut<DumpFacts>,
    mut warmup_module: Option<ResMut<crate::warmup::WarmupModule>>,
) {
    let Some(scene) = scene else { return };
    let started = std::time::Instant::now();
    let mut laps = crate::launch_times::Laps::logged("scene spawn");
    for entity in &old {
        commands.entity(entity).despawn();
    }
    let loaded = &scene.0;
    if let Some(warmup_module) = warmup_module.as_deref_mut()
        && !loaded.name.is_empty()
    {
        warmup_module.0 = Some(crate::warmup::module_of(&loaded.name));
    }
    let bounds = room_bounds(loaded);
    *culling = Culling {
        fight: crate::fight_rooms::FightRooms::new(&loaded.rooms, &bounds),
        bounds,
        shown: Vec::new(),
        picked: Vec::new(),
        picked_at: None,
        controlled_room: None,
    };
    queries.reset(&culling.bounds);
    let (images, mut stores) = assets.split();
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
    let mut spawner = Spawner::sharing(
        &loaded.textures,
        loaded.area_light(),
        images,
        &loaded.images,
    );
    if !loaded.name.is_empty() {
        spawner.maps = crate::material_maps::AreaMaps::of_area(
            loaded.look.as_deref().map(|look| &look.table),
            &loaded.models,
            &loaded.textures,
            |aux| images.add(material_image(aux)),
        );
        *loaded
            .images
            .maps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = spawner.maps.share();
    }
    spawner.in_scene_textures = true;
    if let Some(ground) = &loaded.ground {
        spawner.ground = ground.ground.textures.clone();
    }
    if let Some(walls) = &loaded.walls {
        spawner.walls = walls.rock.textures.clone();
        spawner.wall_shapes = walls.shapes.clone();
        // A scene spawned again from the same shapes counts its own misses.
        if let Some(shapes) = &walls.shapes {
            shapes.forget_missed();
        }
    }
    spawner.default_envmap = loaded.default_envmap.as_deref();
    spawner.prepare_enhanced(lighting.is_some_and(|l| l.enhanced()), images);
    spawner.stored = &loaded.stored_lightmaps;
    laps.lap("textures and materials");
    // Lights in Bevy world space: model offset and bearing, then the
    // light node's rest-pose position.
    let mut lights = Vec::new();
    // The room each light is in, beside it. A placeable's light is in none.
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
        // A room's surfaces, for the rays that find where bolts and blades
        // meet the rooms. A sky's or a backdrop's (a room with no floor)
        // are left out, as nothing flies into them.
        if let Some(room) = room
            && loaded.lit
            && (!loaded.rooms[room].floor.is_empty() || loaded.rooms[room].floor_error.is_some())
        {
            surfaces[room] = crate::shadows::surfaces(placed, game_to_bevy(), frame);
        }
        // A creature's body carries all its lights (`own_fx::BodyLights`),
        // and any room or placeable with animated light controllers drives
        // those lights dynamically each frame in `own_fx`.
        let carried_body = (loaded.own_fx.iter())
            .any(|own| own.model == index && matches!(own.plays, crate::viewer::Plays::Body));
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
    // A mod's sun (`sun`): in place of the game's, the first light that
    // reaches a sun's distance, or as a sun of its own where there is none.
    if let Some(sun) = &loaded.sun {
        let gpu = GpuLight {
            position_radius: (game_to_bevy() * Vec3::from_array(sun.at)).extend(sun.radius),
            color_multiplier: Vec3::from_array(sun.colour).extend(sun.multiplier),
            kind: UVec4::new(0, 2, 0, 0),
            ..Default::default()
        };
        match (lights.iter()).position(|light: &GpuLight| {
            light.position_radius.w >= crate::shadows::SUN_RADIUS && light.kind.x == 0
        }) {
            Some(at) => lights[at] = gpu,
            None => {
                lights.push(gpu);
                light_rooms.push(None);
            }
        }
    }
    // `KJK_FOUND_LIGHTS=<file>`: the lights of that file join the area's
    // lamps (`kjk room-light-fit --found`, step 10). Shadows are cast from
    // them too. A trial's switch.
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
                // The files' lamps and the sun stay: the found lights hold
                // the light they do not explain.
                for light in &found {
                    let (Some(at), Some(colour), Some(radius)) = (
                        three(&light["at"]),
                        three(&light["colour"]),
                        light["radius"].as_f64(),
                    ) else {
                        continue;
                    };
                    // `"rooms": true`: the light reaches the rooms' baked
                    // surfaces too, as a fight's light does. `"way"` and
                    // `"half"` make it a strip: its direction and half its
                    // length in metres (the light kinds' trial).
                    let rooms = light["rooms"].as_bool().unwrap_or(false);
                    let way = three(&light["way"])
                        .map(|way| (game_to_bevy() * way).normalize_or_zero())
                        .unwrap_or(Vec3::ZERO);
                    let half = light["half"].as_f64().unwrap_or(0.0) as f32;
                    // `"aim"` and `"cone"`: the way it shines and how
                    // narrow (`GpuLight::aim`).
                    let aim = three(&light["aim"])
                        .map(|aim| (game_to_bevy() * aim).normalize_or_zero())
                        .unwrap_or(Vec3::ZERO);
                    let cone = light["cone"].as_f64().unwrap_or(0.0) as f32;
                    lights.push(GpuLight {
                        position_radius: (game_to_bevy() * at).extend(radius as f32),
                        color_multiplier: colour.extend(1.0),
                        // A light that reaches the rooms reaches every
                        // placeable too, the static ones included, as a
                        // fight's light does.
                        kind: UVec4::new(
                            0,
                            if rooms {
                                crate::material::LIGHT_DYNAMIC_ALL
                            } else {
                                2
                            },
                            if rooms {
                                crate::material::LIGHT_COMBAT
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
    // Record the scene's resolved lighting mode so `fitted_lights::in_shaders()`
    // turns `FITTED_LIGHTS` on for scenes with mod lighting and off again for
    // areas without it (finding 10). `settings::follow_area` runs before
    // `spawn_scene` when `SettingsPlugin` is active; checking here as well
    // re-specializes existing materials in viewer-only apps without settings.
    let fitted_before = crate::fitted_lights::in_shaders();
    crate::fitted_lights::note_scene_mode(loaded.lighting_mode);
    if crate::fitted_lights::in_shaders() != fitted_before {
        for _ in stores.materials.iter_mut() {}
    }
    // `KJK_FITTED_LIGHTS=on` or mod lighting (D23): the area's own light fittings
    // shine (`fitted_lights`). They reach the rooms and every object, as a
    // fight's light does.
    if crate::fitted_lights::wanted_in_rt_mode(loaded.lighting_mode, loaded.baked) {
        let prebuilt = if std::env::var_os("KJK_FITTED_DUMP").is_none()
            && loaded.lit
            && let Some(prebuilt) = loaded.fitted_lights.clone()
        {
            prebuilt
        } else {
            let fitted = if loaded.lit {
                crate::fitted_lights::lights(loaded)
            } else {
                Vec::new()
            };
            info!("KJK_FITTED_LIGHTS: {} lights", fitted.len());
            crate::fitted_lights::prebuild_from_lights(loaded, &culling.fight, &fitted)
        };
        crate::fitted_lights::fill_grid(stores.buffers, prebuilt.grid);
        crate::fitted_lights::note_grid(true);
        commands.insert_resource(crate::volumetrics::FittedVolumeLights(prebuilt.placed));
    } else {
        commands.insert_resource(crate::volumetrics::FittedVolumeLights::default());
        if crate::fitted_lights::note_grid(false)
            && let Some(mut buffer) = stores.buffers.get_mut(&crate::fitted_lights::GRID)
        {
            // An area under Enhanced Lightmaps with no bake the game shows,
            // after one with a bake: its rooms take no fitted light, as under
            // Enhanced.
            let _ = crate::shader_data::replace_bytes(&mut buffer, crate::fitted_lights::no_grid());
        }
    }
    laps.lap("lights");
    let root = commands
        .spawn((
            Transform::from_rotation(game_to_bevy()),
            Visibility::default(),
            SceneEntity,
            SceneRoot,
        ))
        .id();
    let mut node_entities: Vec<Vec<Entity>> = Vec::with_capacity(loaded.models.len());
    let mut model_roots: Vec<Entity> = Vec::with_capacity(loaded.models.len());
    // The placeables: the doors' and placeables' models but the doors'.
    // A door gets no box. Closed, it stands in its wall, whose baked shadow
    // is there already. Open, it is out of the way. A box popping on and off
    // as it moves would look worse than none.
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
    let mut boxes = crate::shadows::BoxTally::default();
    for (index, placed) in loaded.models.iter().enumerate() {
        let room = loaded
            .rooms
            .iter()
            .position(|room| room.model == Some(index));
        let is_room = !loaded.lit || room.is_some();
        spawner.room = room;
        // A sky or a backdrop is a room with no floor.
        spawner.walled = room.is_some_and(|room| {
            !loaded.rooms[room].floor.is_empty() || loaded.rooms[room].floor_error.is_some()
        });
        spawner.solid = false;
        spawner.bakes = !is_room && !placeables.contains(&index) && !doors.contains(&index);
        spawner.merge_prop = !is_room && placeables.contains(&index) && !doors.contains(&index);
        spawner.room_referenced = referenced_models.contains(&index);
        spawner.vertex_light = loaded.probes.placeables.get(&index).cloned();
        let (model_root, nodes) = spawner.placed(
            &mut commands,
            &mut stores,
            (placed, index, is_room),
            (root, &node_entities, 0),
        );
        if spawner.solid
            && placeables.contains(&index)
            && let Some((shadow, boxed)) = boxes.tiled(&local_triangles(&placed.ir))
        {
            commands.entity(model_root).insert(shadow);
            if !boxed {
                commands.entity(model_root).insert(crate::shadows::TileOnly);
            }
        }
        // A door's meshes get acceleration structures (`ray_structures`).
        if doors.contains(&index) {
            commands
                .entity(model_root)
                .insert(crate::ray_structures::DoorModel);
        }
        if let Some(room) = room {
            commands.entity(model_root).insert(RoomOf(room));
        }
        model_roots.push(model_root);
        node_entities.push(nodes);
    }
    laps.lap("models (rock walls from their bake)");
    if let Some(shapes) = &spawner.wall_shapes
        && shapes.missed() > 0
    {
        warn!(
            "walls: {} rock wall meshes of {} are not in the wall shape bake as this spawn places them, and are drawn unshaped",
            shapes.missed(),
            loaded.name
        );
    }
    spawner.room = None;
    spawner.walled = false;
    spawner.merge_prop = false;
    spawner.room_referenced = false;
    spawner.vertex_light = None;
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
    // Every room's own floor should be found as that room (a room found
    // instead has floor above it there).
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
    facts.0.insert(
        "scene".into(),
        serde_json::json!({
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
                .map(|name| (name.as_str(), crate::viewer::stand_in(loaded, name)))
                .collect::<BTreeMap<_, _>>(),
            "missing_models": loaded.missing_models,
        }),
    );
    let tally_drawn = tally.drawn;
    facts.0.insert(
        "uv_scrolling".into(),
        serde_json::json!(spawner.scrolling.len()),
    );
    facts.0.insert(
        "flipbooks".into(),
        serde_json::json!(spawner.flipbooks.len()),
    );
    // Saber blades: two meshes each (glow sprites, core), rebuilt every
    // frame around the hilt and the camera.
    commands.insert_resource(LiveBlades(vec![LiveBlade::default(); loaded.blades.len()]));
    for (index, spec) in loaded.blades.iter().enumerate() {
        if let Some(&hilt) = model_roots.get(spec.model) {
            spawner.blade(&mut commands, &mut stores, (index, spec), hilt);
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
                        let (_, rotation, translation) = to_mat4(m).to_scale_rotation_translation();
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
    facts
        .0
        .insert("blades".into(), serde_json::json!(loaded.blades.len()));
    crate::scene_fx::spawn(
        &mut commands,
        &loaded.effects,
        (&spawner.textures, &loaded.textures),
        (stores.meshes, stores.buffers, stores.materials),
        &mut refractions,
        loaded.ambient,
    );
    facts.0.insert(
        "cutout_mips".into(),
        serde_json::json!({
            "textures": spawner.cutouts.used.len(),
            "bytes": spawner.cutouts.bytes,
        }),
    );
    let mut animated = AnimatedMaterials::default();
    animated.adopt(&mut spawner);
    commands.insert_resource(animated);
    facts.0.insert(
        "effects".into(),
        serde_json::json!(loaded.effects.items.len()),
    );
    commands.insert_resource(SceneLights {
        all: lights,
        rooms: light_rooms,
        active: None,
    });
    commands.insert_resource(crate::shadows::RoomSurfaces(surfaces));
    laps.lap("the rest");
    crate::launch_times::record(
        "scene spawn (images, meshes, materials)",
        started.elapsed().as_secs_f64() * 1000.0,
    );
    crate::launch_times::mark("scene spawned");
    info!(
        "scene spawn: {:.0} ms in all",
        started.elapsed().as_secs_f64() * 1000.0
    );
    info!(
        "scene {}: {} models, {tally_drawn} meshes, {} textures ({} as DXT blocks), {} missing, {} refused",
        loaded.name,
        loaded.models.len(),
        loaded.textures.len(),
        loaded
            .textures
            .values()
            .filter(|texture| !matches!(texture.encoding, Encoding::Rgba8 | Encoding::Rgba16Float))
            .count(),
        loaded.missing.len(),
        refused.len()
    );
    // A creature whose look does not resolve, or a model the install lacks,
    // stands in the world undrawn: named here, so a player's report says
    // which and why.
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
    SPAWNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The room whose walkable floor is topmost at (x, y), as reone's elevation
/// test finds it (a ray cast down from high above; the nearest hit wins).
fn room_at(rooms: &[RoomView], x: f32, y: f32) -> Option<usize> {
    floor_at(rooms, x, y).map(|(index, _)| index)
}

/// The room whose walkable floor lies under `at` in Z, preferring the
/// vertical band `[at.z - 4.0, at.z + 0.5]` (matching `FightRooms::room_of`)
/// and falling back to the highest floor at or below `at.z + 0.5` for high
/// cameras (pulled-back orbits, tall rooms, cutscene cameras), so multi-story
/// areas (e.g. `101per`, overlapping decks) never pick an upper floor overhead.
fn room_at_z(rooms: &[RoomView], at: Vec3) -> Option<usize> {
    floor_at_z(rooms, at).map(|(index, _)| index)
}

/// That room and its floor's height under `at`: prefers `[at.z - 4.0, at.z + 0.5]`,
/// then falls back to the highest floor at or below `at.z + 0.5`.
fn floor_at_z(rooms: &[RoomView], at: Vec3) -> Option<(usize, f32)> {
    const BELOW: f32 = 4.0;
    const ABOVE: f32 = 0.5;
    floor_at_band(rooms, at.x, at.y, Some((at.z - BELOW, at.z + ABOVE)))
        .or_else(|| floor_at_band(rooms, at.x, at.y, Some((f32::NEG_INFINITY, at.z + ABOVE))))
}

/// That room and its floor's height there.
fn floor_at(rooms: &[RoomView], x: f32, y: f32) -> Option<(usize, f32)> {
    floor_at_band(rooms, x, y, None)
}

/// The room of the highest walkable floor at `(x, y)` within `band` (`min..=max`),
/// or across all Z when `band` is `None`.
fn floor_at_band(
    rooms: &[RoomView],
    x: f32,
    y: f32,
    band: Option<(f32, f32)>,
) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (index, room) in rooms.iter().enumerate() {
        for [a, b, c] in &room.floor {
            let Some(z) = height_at(*a, *b, *c, x, y) else {
                continue;
            };
            if let Some((low, high)) = band
                && (z < low || z > high)
            {
                continue;
            }
            if best.is_none_or(|(_, top)| z > top) {
                best = Some((index, z));
            }
        }
    }
    best
}

/// Where the controlled character stands and the room it stands in: its
/// body's feet in the presented snapshot (the own seat's, seat 0's
/// without one), else the floor under the camera.
fn find_controlled(
    scene: Option<Res<SceneContent>>,
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    cameras: Query<&Transform, crate::lifecycle_view::SceneCamera>,
    (mut at, mut room): (ResMut<ControlledAt>, ResMut<ControlledRoom>),
) {
    let Some(scene) = scene else { return };
    let rooms = &scene.0.rooms;
    // In walk mode the player stands still and the camera is where the
    // player would be.
    let feet = presented
        .as_ref()
        .filter(|_| !crate::walk::on())
        .and_then(|presented| {
            let current = presented.0.current();
            let seat = seat.as_ref().map_or(sim::Seat(0), |seat| seat.0);
            crate::script_fx::feet(current, current.body(seat)?.id)
        });
    let under_eye = || {
        let eye = game_to_bevy().inverse() * cameras.iter().next()?.translation;
        let floor = floor_at_z(rooms, eye)
            .or_else(|| floor_at(rooms, eye.x, eye.y))
            .map_or(eye.z - EYE_HEIGHT, |(_, z)| z);
        Some(eye.with_z(floor))
    };
    let found = feet.or_else(under_eye);
    if at.set_if_neq(ControlledAt(found)) || scene.is_changed() {
        room.set_if_neq(ControlledRoom(found.and_then(|at| {
            room_at_z(rooms, at).or_else(|| room_at(rooms, at.x, at.y))
        })));
    }
}

/// The triangle's height at (x, y), when (x, y) lies over it.
pub(crate) fn height_at(a: [f32; 3], b: [f32; 3], c: [f32; 3], x: f32, y: f32) -> Option<f32> {
    let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if det.abs() < f32::EPSILON {
        return None;
    }
    let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det;
    let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det;
    let w = 1.0 - u - v;
    (u >= 0.0 && v >= 0.0 && w >= 0.0).then(|| u * a[2] + v * b[2] + w * c[2])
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

/// Sizes every camera drawing a headless run's frame 0 by 0 while the frame
/// stands for a minimized window (`size 0 0`), as Bevy sizes the cameras of
/// a minimized window. Bevy then leaves those cameras out of the frame's
/// drawing, and the game's own systems read their size as 0 by 0. When the
/// frame is sized again, every such camera is sized from its image again.
pub(crate) fn minimized_frame(
    minimized: Option<Res<console::FrameMinimized>>,
    target: Option<Res<console::CaptureTarget>>,
    mut cameras: Query<(&mut Camera, &RenderTarget, &mut Projection)>,
) {
    let (Some(minimized), Some(console::CaptureTarget::Image(frame))) =
        (minimized, target.as_deref())
    else {
        return;
    };
    let restored = minimized.is_changed() && !minimized.0;
    if !minimized.0 && !restored {
        return;
    }
    for (mut camera, target, mut projection) in &mut cameras {
        if !matches!(target, RenderTarget::Image(image) if image.handle.id() == frame.id()) {
            continue;
        }
        if restored {
            projection.set_changed();
        } else if let Some(info) = camera.computed.target_info.as_mut() {
            info.physical_size = UVec2::ZERO;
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

/// Shows the rooms `Culling::room_visible` shows from the camera: its
/// room's VIS, the rooms only seen (skies, backdrops), and in an area with
/// fog the rooms near enough that the fog leaves something of them. Of
/// those, the occlusion queries leave out the rooms hidden behind walls and
/// closed doors (`room_queries`). The frustum culling of each mesh then
/// draws only those in view.
#[allow(clippy::type_complexity)]
fn cull_rooms(
    scene: Option<Res<SceneContent>>,
    cameras: Query<(Ref<Transform>, &bevy::camera::primitives::Frustum), With<FlyCamera>>,
    mut rooms: Query<(&RoomOf, &mut Visibility)>,
    (mut culling, controlled): (ResMut<Culling>, Res<ControlledRoom>),
    mut occlusion: crate::room_queries::Occlusion,
    mut facts: ResMut<DumpFacts>,
    (casters, pose_epoch, mut doors, mut last_epoch, mut exempt): (
        Option<Res<crate::shadows::Casters>>,
        Option<Res<crate::shadows::PlaceablePoseEpoch>>,
        Local<Option<Vec<u8>>>,
        Local<u64>,
        Local<Vec<bool>>,
    ),
) {
    let (Some(scene), Ok((camera, frustum))) = (scene, cameras.single()) else {
        occlusion.stop();
        return;
    };
    let all = &scene.0.rooms;
    if all.is_empty() {
        occlusion.stop();
        return;
    }
    let eye = game_to_bevy().inverse() * camera.translation;
    // `find_controlled` runs before this system, so `controlled` already holds
    // the new scene's room; skip `see_controlled` only while the scene itself
    // just changed and `culling.picked` is being rebuilt.
    let controlled_moved = !scene.is_changed() && culling.see_controlled(controlled.0, all.len());
    let moved = camera.is_changed() || controlled_moved || culling.picked.len() != all.len();
    let current = moved.then(|| culling.eye_rooms(all, eye));
    culling.picked_at = Some((camera.translation, camera.rotation));
    let mut picked_changed = false;
    if let Some(current) = &current {
        let from = culling.shown_from(current.clone());
        let picked = culling.pick(all, from.as_deref(), eye, fog_far(&scene));
        *exempt = (0..all.len())
            .map(|index| {
                from.as_deref().is_none_or(|here| here.contains(&index))
                    || crate::fight_rooms::seen_only(&all[index])
            })
            .collect();
        if picked != culling.picked {
            culling.picked = picked;
            picked_changed = true;
        }
    }
    let now_doors = casters.and_then(|casters| casters.sight.as_ref()?.doors.clone());
    let doors_moved = *doors != now_doors;
    *doors = now_doors;
    let now_epoch = pose_epoch.map_or(0, |e| e.discrete_global);
    let pose_changed = *last_epoch != now_epoch;
    *last_epoch = now_epoch;
    let shown = occlusion.decide(
        &culling.picked,
        &exempt,
        eye,
        ((camera.translation, camera.rotation), frustum),
        doors_moved || pose_changed,
    );
    if shown != culling.shown {
        show_rooms(&mut rooms, &shown);
        culling.shown = shown;
    }
    let occluded_count = (0..all.len())
        .filter(|&index| {
            culling.picked.get(index).copied().unwrap_or(false)
                && !culling.shown.get(index).copied().unwrap_or(true)
        })
        .count();
    crate::render_facts::note(
        crate::render_facts::Fact::OccludedRooms,
        occluded_count as u32,
    );
    if !picked_changed && !facts.wanted() {
        return;
    }
    let current = current.unwrap_or_else(|| culling.eye_rooms(all, eye));
    let name = room_names(all, current.as_deref());
    let name = name.as_deref();
    if picked_changed {
        log_picked(name, &culling.picked, false);
    }
    if !facts.wanted() {
        return;
    }
    // `visible` lists the rooms the VIS and the fog pick, which do not
    // depend on when the GPU answers. `occluded` lists those of them the
    // queries hide this frame.
    let visible: Vec<&str> = (0..all.len())
        .filter(|&index| culling.picked[index])
        .map(|index| all[index].name.as_str())
        .collect();
    let occluded: Vec<&str> = (0..all.len())
        .filter(|&index| culling.picked[index] && !culling.shown[index])
        .map(|index| all[index].name.as_str())
        .collect();
    facts.0.insert(
        "culling".into(),
        serde_json::json!({
            "room": name,
            "visible": visible,
            "rooms": all.len(),
            "queries": occlusion.on(),
            "asked": occlusion.asked_count(),
            "bypassed": occlusion.bypassed(),
            "predicted_reveals": occlusion.predicted_reveals(),
            "cut_triggers": occlusion.cut_triggers(),
            "occluded_count": occluded.len(),
            "occluded": occluded,
            "answer_lag_frames": occlusion.lag(),
        }),
    );
}

/// How far from the eye, in metres, the fog of `scene` hides everything.
/// In an area without fog it is infinite.
fn fog_far(scene: &SceneContent) -> f32 {
    scene.0.fog.as_ref().map_or(f32::INFINITY, |fog| fog.far)
}

/// Shows each room whose flag in `shown` is set and hides the others. A
/// room past the end of `shown` shows.
fn show_rooms(rooms: &mut Query<(&RoomOf, &mut Visibility)>, shown: &[bool]) {
    for (room, mut visibility) in rooms {
        visibility.set_if_neq(if shown.get(room.0).copied().unwrap_or(true) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Adds `cull_rooms_at_cut` to `app`. It runs after the camera is placed
/// and the transforms are propagated, and before the rooms' visibility is
/// propagated to their meshes.
pub(crate) fn add_cut_culling(app: &mut App) {
    app.add_systems(
        PostUpdate,
        cull_rooms_at_cut
            .after(bevy::transform::TransformSystems::Propagate)
            .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
    );
}

/// Picks the rooms again on the frame the camera cuts to a new view. This
/// is a deliberate difference from K1 (Q-0770).
///
/// A conversation, a cutscene and a script place the camera in
/// `PostUpdate` (`play_view::draw`). `cull_rooms` has already picked the
/// rooms in `Update` by then, from where the camera stood before. Without
/// this pass the first frame of the new view would show the old view's
/// rooms. The new view's own rooms would be missing, and the clear colour
/// would show where they belong. K1 also picks its rooms one frame late
/// after a cut.
///
/// The camera has cut when it moved more than 1 metre or turned more than
/// 0.18 radians since the rooms were last picked (`room_queries::is_cut`).
/// The occlusion queries hide no room on the frame of a cut, so the rooms
/// picked here are the rooms that show. On the next frame `cull_rooms`
/// sees the same cut, shows the same rooms and asks the queries again.
/// The lights (`pick_lights`) and the grass still follow the camera one
/// frame later.
fn cull_rooms_at_cut(
    scene: Option<Res<SceneContent>>,
    cameras: Query<&Transform, With<FlyCamera>>,
    mut rooms: Query<(&RoomOf, &mut Visibility)>,
    mut culling: ResMut<Culling>,
) {
    let (Some(scene), Ok(camera)) = (scene, cameras.single()) else {
        return;
    };
    let all = &scene.0.rooms;
    let now = (camera.translation, camera.rotation);
    let cut = (culling.picked_at).is_some_and(|before| crate::room_queries::is_cut(before, now));
    if !cut || all.is_empty() || culling.picked.len() != all.len() {
        return;
    }
    let eye = game_to_bevy().inverse() * camera.translation;
    let current = culling.eye_rooms(all, eye);
    let from = culling.shown_from(current.clone());
    let picked = culling.pick(all, from.as_deref(), eye, fog_far(&scene));
    culling.picked_at = Some(now);
    if picked != culling.picked {
        log_picked(
            room_names(all, current.as_deref()).as_deref(),
            &picked,
            true,
        );
    }
    if picked != culling.shown {
        show_rooms(&mut rooms, &picked);
    }
    culling.shown.clone_from(&picked);
    culling.picked = picked;
}

/// The lights that come and go beside the scene's own, as `pick_lights`
/// takes them: carried, bodies', shots', blades' and the powers'.
type MovingLights<'w> = (
    Res<'w, CarriedLights>,
    Res<'w, BodyLights>,
    Res<'w, crate::blaster_view::ShotLights>,
    Res<'w, BladeLights>,
    Option<Res<'w, crate::force_view::ForceLights>>,
);

/// Chooses the lights as reone does: up to `MAX_LIGHTS` lights nearest
/// the camera, each within its radius plus `LIGHT_RADIUS_BIAS`, a fight's
/// (`LIGHT_COMBAT`) before the rest. When the
/// set changes the materials' shared list (`AREA_LIGHTS`) is written anew.
fn pick_lights(
    cameras: Query<Ref<Transform>, With<FlyCamera>>,
    (scene, culling): (Option<Res<SceneContent>>, Res<Culling>),
    lights: Option<ResMut<SceneLights>>,
    (carried, bodies, shots, blades, powers): MovingLights,
    (mut buffers, mut area): (ResMut<Assets<ShaderBuffer>>, ResMut<material::AreaLights>),
    (mut facts, mut picked, mut names): (
        ResMut<DumpFacts>,
        Local<Option<Picked>>,
        Local<RoomNames>,
    ),
) {
    if let Some(scene) = scene.as_ref().filter(|scene| scene.is_changed()) {
        *names = scene.0.rooms.iter().map(|room| room.name.clone()).collect();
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
    let combat = |index: usize| all[index].kind.z == material::LIGHT_COMBAT;
    let priority_combat =
        |index: usize| combat(index) && all[index].kind.w != material::LIGHT_SOURCE_ROOM_ANIMATED;
    let sun = |index: usize| {
        all[index].kind.x == 0 && all[index].position_radius.w >= crate::shadows::SUN_RADIUS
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
    let rooms = scene.as_ref().map_or(&[][..], |scene| &scene.0.rooms[..]);
    let to_game = game_to_bevy().inverse();
    let room_of = |index: usize| {
        let at = to_game * all[index].position_radius.truncate();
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
        if let Some(here) = here.filter(|_| light.position_radius.w < crate::shadows::SUN_RADIUS) {
            light.unseen = culling.fight.unseen(here);
        }
        light
    }));
    (area.0.flash_at, area.0.flash_colour) = flash;
    area.0.enhanced = enhanced;
    area.0.visual_scales = visual_scales;
    area.0.sun_color.w = dark_room_light;
    area.upload(&mut buffers);
    let round = |x: f32| (x * 100.0).round() / 100.0;
    let fights = fight_rooms.iter().map(|&(index, room)| {
        let light = all[index];
        let at = to_game * light.position_radius.truncate();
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
    area: Option<ResMut<material::AreaLights>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(mut area) = area else { return };
    if !material::tiled_lights_enabled() || area.0.light_masks.x == 0 {
        if area.0.tile_viewport != Vec4::ZERO {
            area.0.tile_viewport = Vec4::ZERO;
            area.upload(&mut buffers);
        }
        return;
    }
    let Ok((camera, transform, projection)) = cameras.single() else {
        return;
    };
    let Some(rect) = camera.physical_viewport_rect() else {
        return;
    };
    let size = rect.size();
    if size.x == 0 || size.y == 0 {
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

/// The time animations read: the clock, or what `anim <seconds>` holds.
pub(crate) fn animation_seconds(time: &Time, held: &AnimationTime) -> f32 {
    held.0.unwrap_or_else(|| time.elapsed_secs())
}

/// A surface's scrolling texture, as reone has it: the offset moves by
/// `250 × direction` per second and wraps to [0, 1). Computed from the
/// animation time rather than stepped, so a held time gives the same frame.
fn scroll_uvs(
    time: Res<Time>,
    held: Res<AnimationTime>,
    mut moving: ResMut<AnimatedMaterials>,
    (mut materials, mut animated): (ResMut<Assets<OdysseyMaterial>>, ResMut<material::Animated>),
) {
    moving.prune(&materials);
    animated.prune(&materials);
    let seconds = animation_seconds(&time, &held);
    for &(handle, dir) in &moving.scrolling {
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

/// A new scene's materials take their slots afresh (`material::Animated`).
fn forget_animated(mut animated: ResMut<material::Animated>) {
    animated.forget();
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
        && material::binary_cutout_enabled()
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
#[allow(clippy::too_many_arguments)]
fn sync_lighting_mode_materials(
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    queries: Option<Res<crate::ray_structures::RayQueries>>,
    scene: Option<Res<SceneContent>>,
    mut moving: ResMut<AnimatedMaterials>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut last_state: Local<Option<(bool, bool)>>,
) {
    let Some(lighting) = lighting else { return };
    let enhanced = lighting.enhanced();
    let traced = queries.as_deref().is_some_and(|q| q.traced);
    let prev = *last_state;
    if prev == Some((enhanced, traced)) {
        return;
    }
    *last_state = Some((enhanced, traced));
    crate::rolloff::set_enhanced_in_shaders(enhanced);
    crate::ray_structures::set_traced_in_shaders(traced);
    if let Some((was_enhanced, _)) = prev
        && was_enhanced != enhanced
    {
        let shared = scene.as_ref().map(|scene| &scene.0.images);
        for entry in &mut moving.mode_swapped {
            if let Some((ref name, ref fallback)) = entry.rescaled_diffuse {
                let stock = scene
                    .as_ref()
                    .and_then(|s| s.0.textures.get(name))
                    .or(fallback.as_deref());
                if let Some(stock) = stock {
                    // The shared images give each texture's images once, so
                    // a texture is rescaled once however many materials use it.
                    let (handles, _) =
                        reserve_variant(shared, (name, stock), u8::from(enhanced), &mut images);
                    fill_variant(stock, enhanced, &handles, &mut images);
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
                (entry.id, fb)
            })
            .collect();
        for (id, fb) in updates {
            moving.flipbooks.retain(|(fid, ..)| *fid != id);
            if let Some((frames, fps)) = fb {
                moving.flipbooks.push((id, frames, fps));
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
    for &(handle, ref frames, fps) in &moving.flipbooks {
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

/// A clip looping on a model: each track bound to its node's entity and
/// rest pose.
#[derive(Component, Debug, Clone)]
pub struct Animator {
    clip: std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    scale: f32,
    /// (node entity, rest translation, rest rotation, track index).
    bindings: Vec<(Entity, Vec3, Quat, usize)>,
}

/// A clip's tracks matched to a model's nodes by index, before the model is
/// spawned (`Unbound::bind` takes its node entities).
#[derive(Debug, Clone)]
pub struct Unbound {
    clip: std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    scale: f32,
    /// (node index, rest translation, rest rotation, track index).
    tracks: Vec<(usize, Vec3, Quat, usize)>,
}

/// A clip's tracks matched to `ir`'s nodes (by name, animated nodes at or
/// under the clip's root, as reone); `None` for a clip that keys none of
/// them. A clip of length 0 is a pose.
pub(crate) fn unbound(
    ir: &asset_odyssey::model::ModelIr,
    clip: &std::sync::Arc<asset_odyssey::anim::AnimationIr>,
) -> Option<Unbound> {
    let tracks: Vec<(usize, Vec3, Quat, usize)> = clip
        .bind(ir)
        .into_iter()
        .enumerate()
        .filter_map(|(index, track)| {
            let node = &ir.nodes[index];
            let [x, y, z, w] = node.rotation;
            Some((
                index,
                Vec3::from_array(node.translation),
                Quat::from_xyzw(x, y, z, w),
                track?,
            ))
        })
        .collect();
    (!tracks.is_empty()).then(|| Unbound {
        clip: clip.clone(),
        scale: ir.animation_scale,
        tracks,
    })
}

impl Unbound {
    /// Its tracks bound to the spawned model's node entities.
    pub(crate) fn bind(&self, nodes: &[Entity]) -> Option<Animator> {
        let bindings: Vec<(Entity, Vec3, Quat, usize)> = self
            .tracks
            .iter()
            .filter_map(|&(index, rest_t, rest_r, track)| {
                Some((*nodes.get(index)?, rest_t, rest_r, track))
            })
            .collect();
        (!bindings.is_empty()).then(|| Animator {
            clip: self.clip.clone(),
            scale: self.scale,
            bindings,
        })
    }
}

/// Binds a clip that lasts a while to a model's nodes (`unbound`).
pub(crate) fn animator(
    placed: &Placed,
    clip: &std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    nodes: &[Entity],
) -> Option<Animator> {
    if clip.length <= 0.0 {
        return None;
    }
    unbound(&placed.ir, clip)?.bind(nodes)
}

/// A clip's pose, as reone computes it: position = rest + scale × key, the
/// orientation the key's; nodes without a key keep their rest pose.
fn animate(
    time: Res<Time>,
    held: Res<AnimationTime>,
    slow: Option<Res<crate::loose_view::Slow>>,
    animators: Query<&Animator>,
    mut transforms: Query<&mut Transform>,
) {
    let seconds = animation_seconds(&time, &held) / slow.map_or(1.0, |slow| slow.0.max(0.01));
    for animator in &animators {
        animator.pose(seconds % animator.clip.length, &mut transforms);
    }
}

impl Animator {
    /// This animator with its position keys times `scale` instead of the
    /// model's animation scale (reone plays a cutscene's stunt clips at 1).
    pub(crate) fn at_scale(self, scale: f32) -> Animator {
        Animator { scale, ..self }
    }

    /// The clip's name.
    pub(crate) fn name(&self) -> &str {
        &self.clip.name
    }

    /// The clip's length, seconds.
    pub(crate) fn length(&self) -> f32 {
        self.clip.length
    }

    /// Whether the clip poses node `node`.
    #[cfg(feature = "probes")]
    pub(crate) fn poses(&self, node: Entity) -> bool {
        self.bindings.iter().any(|(entity, ..)| *entity == node)
    }

    /// The clip it plays.
    pub(crate) fn clip(&self) -> &std::sync::Arc<asset_odyssey::anim::AnimationIr> {
        &self.clip
    }

    /// How long a clip takes over from the one before it (seconds): its
    /// own transition time, else a quarter of a second (our
    /// chosen blend time for a clip that names none).
    pub(crate) fn transition(&self) -> f32 {
        if self.clip.transition > 0.0 {
            self.clip.transition
        } else {
            0.25
        }
    }

    /// A bound node's place and turn `at` seconds in.
    fn local(&self, at: f32, (rest_t, rest_r, track): (Vec3, Quat, usize)) -> (Vec3, Quat) {
        let (place, [x, y, z, w]) = self.clip.local(
            Some(track),
            (rest_t.to_array(), rest_r.to_array()),
            self.scale,
            at,
        );
        (Vec3::from_array(place), Quat::from_xyzw(x, y, z, w))
    }

    /// The clip's name, as `model_fx` keys it (lowercase).
    pub(crate) fn clip_name(&self) -> String {
        self.clip.name.to_ascii_lowercase()
    }

    /// Poses the bound nodes as the clip has them `at` seconds in.
    pub(crate) fn pose(&self, at: f32, transforms: &mut impl Transforms) {
        for &(entity, rest_t, rest_r, track) in &self.bindings {
            let (translation, rotation) = self.local(at, (rest_t, rest_r, track));
            transforms.set(entity, |now| Transform {
                translation,
                rotation,
                ..*now
            });
        }
    }

    /// Poses the bound nodes of this clip and of `from` (another clip of
    /// the model, at its own time) `toward` (0 to 1) of the way from
    /// `from`'s pose to this one's: places lerped, turns slerped; a node
    /// one clip keys and the other does not mixes with its rest pose.
    pub(crate) fn pose_from(
        &self,
        at: f32,
        (from, from_at): (&Animator, f32),
        toward: f32,
        transforms: &mut impl Transforms,
    ) {
        let mut mixed: std::collections::BTreeMap<Entity, [(Vec3, Quat); 2]> =
            std::collections::BTreeMap::new();
        for (k, (animator, time)) in [(from, from_at), (self, at)].into_iter().enumerate() {
            for &(entity, rest_t, rest_r, track) in &animator.bindings {
                mixed.entry(entity).or_insert([(rest_t, rest_r); 2])[k] =
                    animator.local(time, (rest_t, rest_r, track));
            }
        }
        for (entity, [(ta, ra), (tb, rb)]) in mixed {
            if let Some(transform) = transforms.write(entity) {
                transform.translation = ta.lerp(tb, toward);
                transform.rotation = ra.slerp(rb, toward);
            }
        }
    }

    /// Mixes the clip `at` seconds in over the bound nodes' pose as it
    /// stands, `weight` (0 to 1) of the way: places lerped, turns slerped.
    pub(crate) fn pose_over(&self, at: f32, weight: f32, transforms: &mut impl Transforms) {
        if weight <= 0.0 {
            return;
        }
        if weight >= 1.0 {
            return self.pose(at, transforms);
        }
        for &(entity, rest_t, rest_r, track) in &self.bindings {
            let (translation, rotation) = self.local(at, (rest_t, rest_r, track));
            if let Some(transform) = transforms.write(entity) {
                transform.translation = transform.translation.lerp(translation, weight);
                transform.rotation = transform.rotation.slerp(rotation, weight);
            }
        }
    }

    /// Adds the clip's motion `at` seconds in to the pose as it stands,
    /// `weight` (0 to 1) of it: each bound node of `turned` turns on by as
    /// much as the clip turns it from its first frame (in the node's own
    /// frame). Only nodes posed afresh this frame take it, or it would
    /// build up.
    pub(crate) fn add_over(
        &self,
        at: f32,
        weight: f32,
        turned: &[Entity],
        transforms: &mut impl Transforms,
    ) {
        for &(entity, rest_t, rest_r, track) in &self.bindings {
            if !turned.contains(&entity) {
                continue;
            }
            let (_, from) = self.local(0.0, (rest_t, rest_r, track));
            let (_, to) = self.local(at, (rest_t, rest_r, track));
            if let Some(transform) = transforms.write(entity) {
                let by = Quat::IDENTITY.slerp(from.inverse() * to, weight);
                transform.rotation = (transform.rotation * by).normalize();
            }
        }
    }

    /// Puts the bound nodes back in their rest pose.
    pub(crate) fn rest(&self, transforms: &mut impl Transforms) {
        for &(entity, rest_t, rest_r, _) in &self.bindings {
            transforms.set(entity, |now| Transform {
                translation: rest_t,
                rotation: rest_r,
                ..*now
            });
        }
    }
}

/// What a live blade (`BladeSpec::live`) should be this frame, by its
/// index in `LoadedScene::blades`; one past the end is out.
#[derive(Resource, Default)]
pub struct LiveBlades(pub Vec<LiveBlade>);

impl LiveBlades {
    pub fn get(&self, spec: usize) -> LiveBlade {
        const OUT: LiveBlade = LiveBlade {
            lit: false,
            trail_ms: 0.0,
        };
        self.0.get(spec).copied().unwrap_or(OUT)
    }
}

/// Where each live blade was drawn this frame, by its index in
/// `LoadedScene::blades`: its hilt and tip in game space (metres), `None`
/// while it is out.
#[derive(Resource, Default)]
pub struct DrawnBlades(pub Vec<Option<[Vec3; 2]>>);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LiveBlade {
    /// Lit: it grows to full length, as JA's cgame grows it
    /// (`asset_ja::Ignition`); out, it shrinks away.
    pub lit: bool,
    /// How long the trail segment it leaves this frame lasts (ms; 0: none).
    pub trail_ms: f32,
}

/// A live blade's state from frame to frame: its length, and where it
/// was the last frames, for its trail.
#[derive(Default)]
struct Live {
    ignition: asset_ja::Ignition,
    recent: std::collections::VecDeque<crate::viewer::TrailKey>,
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
    fn trail(&mut self, key: crate::viewer::TrailKey) {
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
    trail: Vec<crate::viewer::TrailKey>,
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

/// Seconds into a repeating period (the time itself when there is none).
pub(crate) fn within(seconds: f32, period: f32) -> f32 {
    if period > 0.0 {
        seconds % period
    } else {
        seconds
    }
}

fn show_during(
    time: Res<Time>,
    held: Res<AnimationTime>,
    mut models: Query<(&ShownDuring, &mut Visibility)>,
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
    mut models: Query<(&FollowPath, &mut Transform)>,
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

/// `part` as the scene draws a lightmapped mesh of a level, for a program
/// that changes such a mesh while it is shown (the level editor's rooms
/// tool) to put in the old one's place.
pub fn level_mesh(part: &asset_odyssey::model::MeshIr) -> Mesh {
    odyssey_mesh(part, RenderAssetUsages::RENDER_WORLD, true, None)
}

/// `part` as a Bevy mesh: its positions, normals and diffuse UVs, the
/// lightmap's UVs when `lightmapped`; every triangle, or only `piece`'s
/// (corner indices into `part.positions`), its vertices numbered anew so
/// the mesh's bounds are the piece's.
pub(crate) fn odyssey_mesh(
    part: &asset_odyssey::model::MeshIr,
    usage: RenderAssetUsages,
    lightmapped: bool,
    piece: Option<&[u32]>,
) -> Mesh {
    let count = part.positions.len();
    let (vertices, indices): (Vec<u32>, Vec<u32>) = match piece {
        None => ((0..count as u32).collect(), part.indices.clone()),
        Some(corners) => {
            let mut renumbered: BTreeMap<u32, u32> = BTreeMap::new();
            let mut vertices = Vec::new();
            let indices = corners
                .iter()
                .map(|&corner| {
                    *renumbered.entry(corner).or_insert_with(|| {
                        vertices.push(corner);
                        vertices.len() as u32 - 1
                    })
                })
                .collect();
            (vertices, indices)
        }
    };
    fn pick<T: Copy>(values: &[T], vertices: &[u32]) -> Vec<T> {
        vertices.iter().map(|&v| values[v as usize]).collect()
    }
    let v_count = vertices.len();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pick(&part.positions, &vertices));
    if part.normals.len() == count {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, pick(&part.normals, &vertices));
    }
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        if part.uv1.len() == count {
            pick(&part.uv1, &vertices)
        } else {
            vec![[0.0f32; 2]; v_count]
        },
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_1,
        if lightmapped {
            pick(&part.uv2, &vertices)
        } else {
            vec![[0.0f32; 2]; v_count]
        },
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; v_count]);
    mesh.insert_indices(Indices::U32(indices));
    mesh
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

/// Builds the material for one mesh of a mod-shipped lightsaber blade
/// (`BladeSpec::meshes`), kept unlit and unshadowed so directional lamp
/// shading and shadows never darken a 3D inner beam.
pub(crate) fn shipped_odyssey_material(
    image: Option<Handle<Image>>,
    part: &asset_odyssey::model::MeshIr,
    facts: &asset_odyssey::texture::TextureFacts,
    area: &crate::material::AreaLight,
) -> OdysseyMaterial {
    let mut blade_facts = facts.clone();
    // Shipped blade materials never bind an envmap, so a blade texture's
    // alpha is always coverage rather than an envmap mask (`OpaqueEnvMasked`).
    blade_facts.envmap = None;
    if blade_facts.blending == asset_odyssey::texture::Blending::Default
        && blade_facts
            .odd_blending
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("additive"))
    {
        blade_facts.blending = asset_odyssey::texture::Blending::Additive;
    }
    let raw_surface = material::surface(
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
    let lighting = shipped_lighting(part, &blade_facts);
    OdysseyMaterial::new(Vec4::ONE, image, None, None, surface, &lighting, area)
        .opaque_texture(!blade_facts.alpha)
        .culled(!blade_facts.decal)
        .glowing(shipped_glow(surface, has_alpha))
        .unlit_unshadowed()
}

/// How one mesh of a blade a mod ships is lit (`BladeSpec::meshes`), its
/// texture's facts `facts`. A mesh whose texture is a decal glows at full
/// light (`material::decal_glow`), as it does on any other model. The
/// Schematic Lightsaber Mod's blade cores are blended decal meshes with no
/// self-illumination. Lit by the area's lamps alone, they showed grey and
/// dark on the side away from the light.
pub(crate) fn shipped_lighting(
    part: &asset_odyssey::model::MeshIr,
    facts: &TextureFacts,
) -> Lighting {
    Lighting {
        self_illum: material::decal_glow(part.self_illum, Some(facts)),
        ambient: part.ambient,
        diffuse: part.diffuse,
        alpha: part.alpha,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    }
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

/// A mesh of quads. An empty one is given a single degenerate quad: Bevy's
/// mesh allocator logs use-after-free errors for meshes that go empty.
pub(crate) fn blade_mesh(mut positions: Vec<[f32; 3]>, mut uvs: Vec<[f32; 2]>) -> Mesh {
    if positions.is_empty() {
        positions = vec![[0.0; 3]; 4];
        uvs = vec![[0.0; 2]; 4];
    }
    let quads = positions.len() / 4;
    let indices: Vec<u32> = (0..quads as u32)
        .flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| q * 4 + i))
        .collect();
    let count = positions.len();
    let normals = vec![[0.0, 0.0, 1.0]; count];
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0f32; 2]; count]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; count]);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// A blade's trail at `at` (seconds) from its keys, one per client frame
/// it was drawn: every two keys in a row are a segment, a quad from the
/// newer key's edge back to the older one's, showing for the newer key's
/// life and fading out over it, its texture sliding along as it ages.
/// Coloured `color`; none when no segment shows.
fn trail_quads(keys: &[crate::viewer::TrailKey], at: f32, color: [f32; 3]) -> Option<Quads> {
    trail_quads_of(keys, at, |age| [color[0], color[1], color[2], 1.0 - age])
}

/// The trail's untinted second stage over the same segments (JA's
/// `rgbGen identity`: white, with no fade of its own).
fn trail_core_quads(keys: &[crate::viewer::TrailKey], at: f32) -> Option<Quads> {
    trail_quads_of(keys, at, |_| [1.0; 4])
}

/// The trail's quads and, when the blade draws one (`with_core`), those of
/// its core over the same segments.
fn trail_and_core(
    keys: &[crate::viewer::TrailKey],
    at: f32,
    color: [f32; 3],
    with_core: bool,
) -> (Option<Quads>, Option<Quads>) {
    let core = with_core.then(|| trail_core_quads(keys, at)).flatten();
    (trail_quads(keys, at, color), core)
}

fn trail_quads_of(
    keys: &[crate::viewer::TrailKey],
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

/// `blade_mesh` with vertex colours; never empty: an invisible quad keeps
/// the mesh allocated.
pub(crate) fn coloured_quads(
    mut positions: Vec<[f32; 3]>,
    mut uvs: Vec<[f32; 2]>,
    mut colours: Vec<[f32; 4]>,
) -> Mesh {
    if positions.is_empty() {
        positions = vec![[0.0; 3]; 4];
        uvs = vec![[0.0; 2]; 4];
        colours = vec![[0.0; 4]; 4];
    }
    let mut mesh = blade_mesh(positions, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
    mesh
}

/// Triangles by `indices` with texture coordinates and colours (an
/// emitter's chunks); a degenerate quad when there are none, as
/// `coloured_quads`.
pub(crate) fn coloured_triangles(
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
) -> Mesh {
    if indices.is_empty() {
        return coloured_quads(Vec::new(), Vec::new(), Vec::new());
    }
    let count = positions.len();
    let normals = vec![[0.0, 0.0, 1.0]; count];
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0f32; 2]; count]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colours);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// A repeatable stand-in for the game's per-frame random number in
/// [-1, 1], from the animation time and a counter, so held shots repeat.
fn flicker(seconds: f32, salt: u32) -> f32 {
    let x = crate::view_rng::mix32_salted((seconds * 1000.0) as u32, salt);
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
    (time, held): (Res<Time>, Res<AnimationTime>),
    mut blades: Query<&mut Blade>,
    lives: Res<LiveBlades>,
    mut drawn: ResMut<DrawnBlades>,
    transforms: Query<&GlobalTransform, Without<crate::legacy_blend::DynamicLegacyBounds>>,
    cameras: Query<&GlobalTransform, With<FlyCamera>>,
    mut stores: crate::model_fx::SprayStores,
    mut part_vis: Query<
        (
            &mut Visibility,
            &mut Transform,
            &mut GlobalTransform,
            &mut bevy::camera::primitives::Aabb,
            &mut crate::legacy_blend::DynamicLegacyBounds,
        ),
        Without<FlyCamera>,
    >,
    (mut lights, mut facts): (ResMut<BladeLights>, ResMut<DumpFacts>),
    mut capsules: ResMut<Assets<crate::saber_capsule::CapsuleMaterial>>,
) {
    let Ok(camera) = cameras.single() else {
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
                live.trail(crate::viewer::TrailKey {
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
                    (Vec3::ZERO, crate::legacy_blend::DynamicLegacyBounds::Empty)
                } else if let Some(aabb) =
                    crate::legacy_blend::aabb_from_positions(&trail.positions)
                {
                    let mid = Vec3::from(aabb.center);
                    for p in &mut trail.positions {
                        *p = (Vec3::from_array(*p) - mid).to_array();
                    }
                    for p in &mut core.positions {
                        *p = (Vec3::from_array(*p) - mid).to_array();
                    }
                    (
                        mid,
                        crate::legacy_blend::DynamicLegacyBounds::Box(
                            bevy::camera::primitives::Aabb {
                                center: Vec3::ZERO.into(),
                                half_extents: aabb.half_extents,
                            },
                        ),
                    )
                } else {
                    (
                        Vec3::ZERO,
                        crate::legacy_blend::DynamicLegacyBounds::Unbounded,
                    )
                };
                let trail_vis = if empty {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                };
                let trail_xf = Transform::from_translation(trail_mid);
                let trail_gxf = GlobalTransform::from_translation(trail_mid);
                let trail_aabb = match trail_bounds {
                    crate::legacy_blend::DynamicLegacyBounds::Box(aabb) => aabb,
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
                        bounds.set_if_neq(crate::legacy_blend::DynamicLegacyBounds::Empty);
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
        let blade_bounds = crate::legacy_blend::DynamicLegacyBounds::Box(
            bevy::camera::primitives::Aabb::from_min_max(
                (origin.min(start) - pad) - mid,
                (origin.max(start) + pad) - mid,
            ),
        );
        let blade_aabb = match blade_bounds {
            crate::legacy_blend::DynamicLegacyBounds::Box(aabb) => aabb,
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
            *slot = Some([to_game * origin, to_game * start]);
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
            let enhanced = crate::rolloff::enhanced_in_shaders();
            for tube in &blade.capsule {
                let (radius, glow) = match tube.part {
                    Part::Core => (w, BLADE_CORE_GLOW),
                    Part::Glow => (r, BLADE_GLOW),
                };
                let brightness = if enhanced { glow } else { 1.0 };
                let placed = crate::saber_capsule::placed(origin, start, radius);
                if let Ok((mut vis, mut xf, mut gxf, mut aabb, mut bounds)) =
                    part_vis.get_mut(tube.entity)
                {
                    vis.set_if_neq(Visibility::Inherited);
                    xf.set_if_neq(placed);
                    gxf.set_if_neq(GlobalTransform::from(placed));
                    aabb.set_if_neq(UNIT_BOX);
                    bounds.set_if_neq(crate::legacy_blend::DynamicLegacyBounds::Box(UNIT_BOX));
                }
                if capsules
                    .get(&tube.material)
                    .is_some_and(|made| made.capsule.brightness != brightness)
                    && let Some(mut made) = capsules.get_mut(&tube.material)
                {
                    made.capsule.brightness = brightness;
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
        kind: material::fight_kind(false),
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
    world.init_resource::<crate::dangly::SwaySlots>();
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
    world.init_resource::<crate::dangly::SwaySlots>();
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
    let part = asset_odyssey::model::MeshIr {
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
    };
    let area = crate::material::AreaLight::ambient([0.2; 3]);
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

    let name_ok = crate::viewer::weapon_fallback_name("w_hvyblstr_006").as_deref()
        == Some("w_hvyblstr_001")
        && crate::viewer::weapon_fallback_name("w_hvyblstr_001").is_none()
        && crate::viewer::weapon_fallback_name("g_w_null").is_none();
    let k1_status = match crate::k1_resolver() {
        Some(resolver) => {
            let mut cache = BTreeMap::new();
            let loaded = crate::viewer::load_weapon_model(&mut cache, &resolver, "w_hvyblstr_006")?;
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
    let dead_outlier = crate::viewer::klm_is_dead(&klm, &stored);

    let mut lit_bytes = Vec::with_capacity(64 * 8);
    for _ in 0..64 {
        lit_bytes.extend_from_slice(&pack_texel([0.05, 0.05, 0.05, 1.0]));
    }
    let lit_klm = TextureIr {
        mips: vec![lit_bytes],
        ..klm
    };
    let keep_lit = !crate::viewer::klm_is_dead(&lit_klm, &stored);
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

    let weapon_base = material::weapon_surface(
        material::surface_for_lighting(
            (0, false),
            1.0,
            (Some(&binary), &weapon_or_worn_facts),
            true,
        ),
        &weapon_or_worn_facts,
        true,
    );
    let weapon_after = promoted_surface(weapon_base, (0, false, 1.0, false, true), Some(&binary));

    let worn_base = material::worn_surface(
        material::surface_for_lighting(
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
    let saber_surf = material::surface((0, false), 1.0, (Some(&saber_facts), &[&saber_facts]));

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

    let mut app = crate::probe_kit::scene_app();
    let mut prepasses = crate::prepasses::Prepasses::default();
    prepasses.depth = crate::prepasses::DepthCoverage::Full;
    prepasses.motion = true;
    app.add_plugins(crate::motion_proxy::MotionProxyPlugin)
        .init_resource::<AnimatedMaterials>()
        .insert_resource(crate::rolloff::LightingMode::Enhanced)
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
        .insert_resource(crate::rolloff::LightingMode::Classic);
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
        .insert_resource(crate::rolloff::LightingMode::Enhanced);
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
    ir.rescale_alpha_mips_for_coverage(material::PUNCH_THROUGH_CUT, 2.5);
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
    bc3_ir.rescale_alpha_mips_for_coverage(material::PUNCH_THROUGH_CUT, 2.5);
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
    ir.rescale_alpha_mips_for_coverage(material::PUNCH_THROUGH_CUT, 2.5);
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
    bar2_ir.rescale_alpha_mips_for_coverage(material::PUNCH_THROUGH_CUT, 2.5);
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
        || Cow::Owned(rescaled_cutout_ir(&ir, material::PUNCH_THROUGH_CUT)),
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
    ir.rescale_alpha_mips_for_coverage(material::PUNCH_THROUGH_CUT, 2.5);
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
    world.init_resource::<crate::dangly::SwaySlots>();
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
