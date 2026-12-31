//! The scene's shared vocabulary: what a run draws, named for the code that
//! is not the renderer. It holds the scene's resources and markers, the
//! camera's bundles and fly controls, the conversion from the game's space
//! (Z up) to Bevy's (Y up), the bones' animator, the blades' records, and
//! the helpers that turn a model's textures and meshes into Bevy's images
//! and meshes. The renderer's half, which spawns the scene's models with
//! their materials and lights, is `game_render`'s `spawn`.

#[cfg(feature = "probes")]
pub mod camera_room_probes;

use crate::asset_shelf::Shelf;
use crate::lights::GpuLight;
use crate::transforms::Transforms;
use crate::viewer::{LoadedScene, Placed, RoomView};
use asset_odyssey::model::Matrix;
use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::asset::RenderAssetUsages;
use bevy::camera::{CameraOutputMode, ClearColorConfig, CompositingSpace, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::render_resource::{
    BlendState, Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor,
    TextureViewDimension,
};
use console::{AnimationTime, CameraPose, DumpFacts};
use fmt_odyssey::lip::{Lip, SHAPE_SECONDS};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};

pub use crate::active_scenes::{
    ActiveFrameResolver, ActiveScenes, CellAdded, CellAreaData, CellMember, CellModelHandle,
    CellRemoved, CellRenderState, CellRootXform, CellSceneEntry, CellSceneRoot, CellStaticHandle,
    DDGI_FAR_CELLS_PER_BLOCK, DDGI_NEAR_CELLS_PER_BLOCK, DeferredPrimaryRev, DormantCell,
    FlatFrames, FrameResolver, ORIGIN_SNAP_XZ_MM, ORIGIN_SNAP_Y_MM, PendingTeardown,
    PrimaryCellChanged, PrimaryScene, PrimarySceneRev, RenderCell, RenderOrigin, TeardownPolicy,
    cell_root_transform, cell_root_xform, has_primary_scene, primary_scene_changed,
    set_primary_scene_commands, set_primary_scene_world, set_primary_scene_world_with_meta,
    sync_primary_rev, to_bevy_world, to_game_world,
};
/// The frame size of a headless run unless `--size` says otherwise.
pub const HEADLESS_SIZE: (u32, u32) = (1280, 720);

#[derive(Resource)]
pub struct Headless(pub bool);

/// Where a new scene is spawned in `Update` (`spawn::spawn_scene`), for the
/// systems that must run before it or after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SceneSpawn;

/// The headless frame size (width, height).
#[derive(Resource)]
pub struct FrameSize(pub u32, pub u32);

/// Marker inserted by tools such as `kjk_studio` that inspect or edit
/// `LoadedScene::textures` pixels live after scene spawn, disabling
/// post-spawn CPU pixel pruning.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct KeepSceneTexturePixels;

/// The camera's direction in game space, kept so the fly controls and
/// `camera` commands agree on it.
#[derive(Component, Default)]
pub struct FlyCamera {
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
}

/// A module room's root entity: index into `LoadedScene::rooms`.
#[derive(Component)]
pub struct RoomOf(pub usize);

/// On a mesh that a rendering system draws as part of a room, such as a
/// room's grass: the room's index in `LoadedScene::rooms`. The room
/// culling counts such a mesh with the rooms, not as an object.
#[derive(Component, Clone, Copy, Debug)]
pub struct RoomPart(pub usize);

/// A placed model's root: its owning [`RenderCell`], its append-only index in
/// `LoadedScene::models`, and its node entities (in the model's node order),
/// for systems that pose it live.
#[derive(Component)]
pub struct SceneModel {
    pub cell: RenderCell,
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
#[derive(Resource, Default, Clone)]
pub struct Culling {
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
    /// Whether every room shows, as in a minigame (`show_every_room`).
    every_room: bool,
    /// What the rooms give a fight's light (its room, the rooms it does
    /// not reach), worked out when the scene is spawned.
    pub fight: crate::fight_rooms::FightRooms,
}

/// Whether two boxes, each its lowest and highest corner, come within
/// `margin` of each other on every axis.
pub fn boxes_meet(
    (low, high): (Vec3, Vec3),
    (other_low, other_high): (Vec3, Vec3),
    margin: f32,
) -> bool {
    let margin = Vec3::splat(margin);
    (low - margin).cmple(other_high).all() && (high + margin).cmpge(other_low).all()
}

impl Culling {
    /// The culling of a newly loaded scene: each room's bounds and what the
    /// rooms give a fight's light, and nothing picked yet.
    pub fn of_scene(loaded: &LoadedScene) -> Culling {
        let bounds = room_bounds(loaded);
        Culling {
            fight: crate::fight_rooms::FightRooms::new(&loaded.rooms, &bounds),
            bounds,
            shown: Vec::new(),
            picked: Vec::new(),
            picked_at: None,
            controlled_room: None,
            every_room: false,
        }
    }

    /// Shows every room while `on`, wherever the camera is, or goes back to
    /// picking them. Returns whether this changed.
    ///
    /// A minigame needs it. A swoop bike passes 10 metres of track in the
    /// few frames that an occlusion query takes to answer, so a room of the
    /// track could still be hidden when the bike reaches it (#1147). The
    /// controlled character is parked in the first room for the whole race
    /// and does not say which rooms show. A track has about 12 rooms, and
    /// each mesh outside the camera's view is still left out.
    fn show_every_room(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.every_room, on) != on
    }

    /// Shifts cached camera pose inside `Culling` by `-shift_bevy` on a
    /// `RenderOrigin` rebase so `cull_rooms_at_cut` does not false-trigger.
    pub fn shift_origin(&mut self, shift_bevy: Vec3) {
        if let Some((at, _)) = &mut self.picked_at {
            *at -= shift_bevy;
        }
    }

    /// Each room's model's corners, lowest and highest; `None` without one.
    pub fn bounds(&self) -> &[Option<(Vec3, Vec3)>] {
        &self.bounds
    }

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
    pub fn shows(&self, room: usize) -> bool {
        self.shown.get(room).copied().unwrap_or(true)
    }

    pub fn shown(&self) -> &[bool] {
        &self.shown
    }

    /// Puts in `out` the rooms whose model's bounds, grown by `margin`
    /// metres, meet the box from `low` to `high` (game space). A room that
    /// is only seen (a sky) is left out, because its bounds can hold the
    /// whole area. `out` stays empty for a box that meets no room.
    pub fn rooms_meeting(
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
    /// camera) gives `None`, and so does a minigame (`show_every_room`). Then
    /// every room shows.
    fn shown_from(&self, camera: Option<Vec<usize>>) -> Option<Vec<usize>> {
        let mut here = camera.filter(|_| !self.every_room)?;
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
pub(crate) fn room_names(rooms: &[RoomView], current: Option<&[usize]>) -> Option<String> {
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
pub(crate) fn log_picked(name: Option<&str>, picked: &[bool], cut: bool) {
    info!(
        "room {}: {} of {} rooms visible{}",
        name.unwrap_or("(none)"),
        picked.iter().filter(|&&shown| shown).count(),
        picked.len(),
        if cut { " after a camera cut" } else { "" }
    );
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
pub fn room_bounds(loaded: &crate::viewer::LoadedScene) -> Vec<Option<(Vec3, Vec3)>> {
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
pub struct ControlledRoom(pub Option<usize>);

/// Where the controlled character stands (game space, metres): its feet
/// as the sim presents them, else (the viewers, no sim) on the floor
/// under the camera (the eye height under it off every floor).
#[derive(Resource, Default, Clone, Copy, PartialEq, Debug)]
pub struct ControlledAt(pub Option<Vec3>);

/// What a scene spawned at its top level: despawned (with everything
/// under it) when the next scene replaces it.
#[derive(Component)]
pub struct SceneEntity;

/// The scene's root, game space (metres, +Z up) turned to Bevy's: models
/// placed in the world hang from it.
#[derive(Component)]
pub struct SceneRoot;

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

/// The pose that frames a lone model: from its front (models face the
/// game's +Y), a little to the side and above, far enough to fit it.
/// The game-space box `models`' meshes fill at rest; `None` for none.
pub fn bounds(models: &[Placed]) -> Option<(Vec3, Vec3)> {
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

/// What a scene's camera sees with, which every pipeline it draws with
/// depends on (`warmup::prewarm` makes one the same). Heat haze, glow
/// shells, refraction, speed blur, ring distortion and the modern water read
/// the transmission texture, which Bevy binds only for a camera with
/// `ScreenSpaceTransmission`.
pub fn camera_view() -> impl Bundle {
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
pub struct EncodedView;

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
pub fn fly(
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
pub static BLOCKS_ON_GPU: AtomicBool = AtomicBool::new(false);

/// The longest side of a texture the GPU takes, in texels. It is set once
/// the render device is up. Until then it is wgpu's default limit, which
/// the GPUs the game runs on meet.
pub static TEXTURE_SIDE: AtomicU32 = AtomicU32::new(8192);

/// The longest side of a texture the GPU takes (`TEXTURE_SIDE`).
pub fn texture_side() -> u32 {
    TEXTURE_SIDE.load(Ordering::Relaxed)
}

/// Counts every time [`upload`] fell back to a 1x1 black placeholder because
/// a texture had stripped pixels or zero dimensions. Must stay `0` across
/// every normal play path, staging path, soak, and Studio test.
static UPLOAD_FALLBACK_COUNT: AtomicU64 = AtomicU64::new(0);
/// Caps diagnostic warnings for fallback uploads so a misconfigured path never
/// floods the log while still surfacing clearly in bug reports.
static UPLOAD_FALLBACK_WARNED: AtomicU64 = AtomicU64::new(0);

/// Returns the process-wide count of 1x1 black fallback texture uploads.
pub fn upload_fallback_count() -> u64 {
    UPLOAD_FALLBACK_COUNT.load(Ordering::Relaxed)
}

/// Resets the fallback counter for isolated probe runs.
#[cfg(feature = "probes")]
pub fn reset_upload_fallback_count() {
    UPLOAD_FALLBACK_COUNT.store(0, Ordering::Relaxed);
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

/// Quality tier shared by `display.character_detail` (character LOD selection)
/// and `display.texture_detail` (3D scene texture mip capping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailTier {
    Low,
    Medium,
    #[default]
    High,
}

impl DetailTier {
    pub fn named(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "low" => Self::Low,
            "medium" | "med" => Self::Medium,
            _ => Self::High,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
        }
    }

    fn from_u8(raw: u8) -> Self {
        match raw {
            0 => Self::Low,
            1 => Self::Medium,
            _ => Self::High,
        }
    }

    /// Maximum longest side for 3D diffuse/bump textures, or `None` when uncapped.
    pub fn diffuse_cap(self) -> Option<u32> {
        match self {
            Self::Low => Some(1024),
            Self::Medium => Some(2048),
            Self::High => None,
        }
    }

    /// Maximum longest side for companion PBR maps (`_n`, `_rm`, `_h`, `_g`),
    /// or `None` when uncapped.
    pub fn companion_cap(self) -> Option<u32> {
        match self {
            Self::Low => Some(512),
            Self::Medium => Some(1024),
            Self::High => None,
        }
    }
}

static CHARACTER_DETAIL: AtomicU8 = AtomicU8::new(2);
static TEXTURE_DETAIL: AtomicU8 = AtomicU8::new(2);

/// Current character geometry detail tier (`display.character_detail`).
pub fn character_detail() -> DetailTier {
    DetailTier::from_u8(CHARACTER_DETAIL.load(Ordering::Relaxed))
}

/// Sets the character geometry detail tier for subsequent area/character loads.
pub fn set_character_detail(tier: DetailTier) {
    CHARACTER_DETAIL.store(tier.as_u8(), Ordering::Relaxed);
}

/// Current 3D texture mip detail tier (`display.texture_detail`).
pub fn texture_detail() -> DetailTier {
    DetailTier::from_u8(TEXTURE_DETAIL.load(Ordering::Relaxed))
}

/// Sets the 3D texture mip detail tier for subsequent area/character loads.
pub fn set_texture_detail(tier: DetailTier) {
    TEXTURE_DETAIL.store(tier.as_u8(), Ordering::Relaxed);
}

/// The parts of a character that have a texture size of their own in the
/// options (`display.texture_heads`, `display.texture_bodies` and
/// `display.texture_hair`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CharacterPart {
    Body,
    /// A head and everything on it but the hair, such as the eyes and teeth.
    Head,
    /// Hair, brows and lashes (`material_maps::SurfaceKind::Hair`).
    Hair,
}

/// The longest side of each `CharacterPart`'s textures, in texels. 0 follows
/// `texture_detail`.
static PART_SIDES: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

/// Sets the longest side of the textures of `part` for subsequent loads.
/// `None` follows Texture Detail.
pub fn set_character_texture_side(part: CharacterPart, side: Option<u32>) {
    PART_SIDES[part as usize].store(side.unwrap_or(0), Ordering::Relaxed);
}

/// The longest side the options allow the textures of `part`. `None` follows
/// Texture Detail.
pub fn character_texture_side(part: CharacterPart) -> Option<u32> {
    Some(PART_SIDES[part as usize].load(Ordering::Relaxed)).filter(|&side| side > 0)
}

/// `texture` of `part` of a character with its largest levels dropped as the
/// options ask. A size chosen for the part counts for every one of its maps,
/// and in place of Texture Detail.
pub fn cap_character_texture(
    texture: TextureIr,
    part: CharacterPart,
    is_companion: bool,
) -> TextureIr {
    match character_texture_side(part) {
        Some(limit) if !texture.cube => texture.cap_mips(limit).unwrap_or(texture),
        Some(_) => texture,
        None if is_companion => cap_companion_texture(texture),
        None => cap_scene_texture(texture, false),
    }
}

/// Applies the current `display.texture_detail` whole-mip cap to a 3D scene
/// texture, skipping lightmaps and cube maps.
pub fn cap_scene_texture(texture: TextureIr, is_lightmap: bool) -> TextureIr {
    if is_lightmap || texture.cube {
        return texture;
    }
    match texture_detail().diffuse_cap() {
        Some(limit) => texture.cap_mips(limit).unwrap_or(texture),
        None => texture,
    }
}

/// Applies the current `display.texture_detail` whole-mip cap to a companion
/// PBR data map (`_n`, `_rm`, `_h`, `_g`).
pub fn cap_companion_texture(texture: TextureIr) -> TextureIr {
    if texture.cube {
        return texture;
    }
    match texture_detail().companion_cap() {
        Some(limit) => texture.cap_mips(limit).unwrap_or(texture),
        None => texture,
    }
}

/// Returns the active anisotropic filtering clamp applied to newly uploaded
/// textures (`ANISOTROPY`).
pub fn current_anisotropy() -> u16 {
    ANISOTROPY.load(Ordering::Relaxed)
}

/// Probe helper to override `ANISOTROPY` (must be restored by a RAII guard).
#[cfg(feature = "probes")]
pub fn set_anisotropy_for_probe(samples: u16) {
    ANISOTROPY.store(samples, Ordering::Relaxed);
}

/// `texture` for any material: a DXT1 with holes is decoded (its holes
/// opaque black), as only the scene's material samples it as the games did.
pub fn image(texture: &TextureIr) -> Image {
    if texture.encoding == Encoding::Bc1Holes {
        return upload(&texture.decoded());
    }
    upload(texture)
}

/// `texture` for the scene's material (`OdysseyMaterial`), which takes a
/// texture without alpha as opaque (`opaque_texture`): DXT1 with holes
/// stays in blocks.
pub fn material_image(texture: &TextureIr) -> Image {
    upload_named(None, texture)
}

/// [`material_image`] with `name` attached for diagnostics if upload falls back.
pub fn material_image_named(name: &str, texture: &TextureIr) -> Image {
    upload_named(Some(name), texture)
}

/// A texture's frames, one image each, and how many it plays a second
/// (none for a still texture).
pub type Frames = (Vec<Handle<Image>>, f32);

/// The images of `texture` for a glow or a shell: one a frame, and the rate.
pub fn texture_frames(texture: &TextureIr, images: &mut Assets<Image>) -> Frames {
    flipbook_images(texture, images)
        .unwrap_or_else(|| (vec![images.add(material_image(texture))], 0.0))
}

/// A flip-book texture's frames (`proceduretype cycle`), one image each,
/// and its rate; none for a texture of one frame.
pub fn flipbook_images(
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

/// The images of the large textures among `textures`. To make one is to copy
/// its pixels, and the many textures of a hero character took up to 60 ms of
/// the frame that shows it. The thread that loads the character calls this.
pub fn images_ahead(textures: &BTreeMap<String, TextureIr>) -> BTreeMap<String, Image> {
    const LARGE: u32 = 1024 * 1024;
    (textures.iter())
        .filter(|(_, texture)| texture.width * texture.height >= LARGE)
        .map(|(name, texture)| (name.clone(), material_image(texture)))
        .collect()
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

pub(crate) fn upload(texture: &TextureIr) -> Image {
    upload_named(None, texture)
}

pub(crate) fn upload_named(name: Option<&str>, texture: &TextureIr) -> Image {
    // Safety net (B3/M9): never pass a pixel-stripped or zero-dimension
    // texture to wgpu (`mip_level_count == 0` triggers a validation error).
    if !texture.has_pixels() {
        UPLOAD_FALLBACK_COUNT.fetch_add(1, Ordering::Relaxed);
        if UPLOAD_FALLBACK_WARNED.fetch_add(1, Ordering::Relaxed) < 8 {
            let what = name.unwrap_or("<unnamed>");
            warn!(
                texture = what,
                width = texture.width,
                height = texture.height,
                cube = texture.is_cube(),
                mips = texture.mips.len(),
                faces = texture.faces.len(),
                "uploading pixel-stripped or empty texture; using 1x1 black fallback"
            );
        }
        let mut fallback = Image::new_fill(
            Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        fallback.texture_descriptor.mip_level_count = 1;
        return fallback;
    }
    // A texture read by name was fitted when it was read (`viewer::texture`);
    // this catches any other.
    if let Some(fitted) = fit_to_gpu(texture, name) {
        return upload_named(name, &fitted);
    }
    if texture.encoding.is_blocks() && !BLOCKS_ON_GPU.load(Ordering::Relaxed) {
        return upload_named(name, &texture.decoded());
    }
    let cube = texture.is_cube();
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
        Encoding::Bc5 => TextureFormat::Bc5RgUnorm,
        Encoding::Bc7 => TextureFormat::Bc7RgbaUnorm,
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
    image.texture_descriptor.mip_level_count = if cube {
        texture.faces[0].len() as u32
    } else {
        texture.mips.len() as u32
    };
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

/// Every light in the scene, and the ones the shader gets now (`None`
/// until the scene's first are picked).
#[derive(Resource, Default)]
pub struct SceneLights {
    pub all: Vec<GpuLight>,
    /// The room each of `all` is in (`LoadedScene::rooms`). A placeable's
    /// light is in none.
    pub rooms: Vec<Option<usize>>,
    /// The lights of the shader's list now, in its order: their places in
    /// `all`, then past it the carried and fight lights' (`pick_lights`).
    pub active: Option<Vec<usize>>,
}

/// Lights that move with what carries them (a worn item's light,
/// `script_fx`), in Bevy world space, as of this frame: candidates beside
/// the scene's.
#[derive(Resource, Default, PartialEq)]
pub struct CarriedLights(pub Vec<GpuLight>);

/// The lights creatures' bodies carry, where their nodes stand and as
/// their clips key them (`own_fx`), in Bevy world space, as of this frame:
/// candidates beside the scene's.
#[derive(Resource, Default, PartialEq)]
pub struct BodyLights(pub Vec<GpuLight>);

/// Where the rooms and placeables are posed by their clips (`own_fx`): after
/// the play view, before the minigame's view.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OwnFxPosed;

/// Where the rooms' and placeables' particles are drawn (`own_fx`): after the
/// minigame's camera is placed, before the transforms are propagated.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OwnFxDrawn;

/// The clips each creature body plays this frame and how far into each
/// (seconds), by its model's index: written by the cast for the bodies it
/// poses, read for their emitters (`viewer::Plays::Body`, `own_fx`).
#[derive(Resource, Default)]
pub struct BodyClips(pub BTreeMap<usize, Vec<(Arc<asset_odyssey::anim::AnimationIr>, f32)>>);

/// Scene model indices posed by a staged cutscene's stunt clips this frame
/// (`play_view::stage_stunts`), so `own_fx::pose` does not overwrite their
/// nodes with their default placeable clips.
#[derive(Resource, Default)]
pub struct StagedModels(pub BTreeSet<usize>);

/// The lit blades' lights (`draw_blades`), in Bevy world space, as of the
/// last frame drawn: a fight's lights (`LIGHT_COMBAT`), so a saber tints
/// the walls and floor about it in its colour.
#[derive(Resource, Default, PartialEq)]
pub struct BladeLights(pub Vec<GpuLight>);

/// The powers' lights as of this frame (lightning's), in Bevy's space:
/// candidates beside the scene's (`spawn::pick_lights`), written by the
/// Force effects' drawing (`force_view`).
#[derive(Resource, Default, PartialEq)]
pub struct ForceLights(pub Vec<GpuLight>);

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
    ///
    /// A texture that takes the pixels of another one (`TextureFacts::shares`)
    /// has an entry of its own with the other's image, so both draw one image.
    images: std::sync::Mutex<BTreeMap<ImageKey, SharedImage>>,
    /// Stock images that a loading thread made of large textures
    /// (`images_ahead`), by the texture's name. The next spawn takes them.
    pub ahead: std::sync::Mutex<BTreeMap<String, Image>>,
    /// The models of the character that is spawned now, when it came in
    /// portions (`crate::arrival`). Its shadow meshes are made of them off the
    /// frame, and their corners are known.
    pub arrived: std::sync::Mutex<Vec<crate::arrival::Arrived>>,
    /// What was counted in the textures of that character before.
    pub counted: std::sync::Mutex<crate::material_maps::Counted>,
    /// The meshes of the dressed bodies in the scene (`crate::remade`), each
    /// with whether it has bounds for its bones. A character that spawns later
    /// with the same body takes them again.
    pub body_meshes: MeshShelf<bool>,
    /// The shadow meshes of the dressed bodies in the scene, each with the
    /// nodes that move it.
    pub body_shadows: MeshShelf<Vec<usize>>,
    /// One copy of each stock texture that a cut-out material keeps for a
    /// change of lighting mode (`ModeSwapped::rescaled_diffuse`).
    textures: std::sync::Mutex<BTreeMap<String, std::sync::Weak<TextureIr>>>,
    /// Cut-out images that spawns reserved and a material uses. The
    /// `build_cutouts` system builds them before the frame is drawn.
    pub cutout_jobs: std::sync::Mutex<Vec<(Arc<TextureIr>, VariantImages)>>,
    /// The area's look of the maps and its prepared height maps
    /// (`material_maps::AreaMaps::of_area`). Everything spawned in the area
    /// later draws its maps with them too.
    pub maps: std::sync::Mutex<crate::material_maps::AreaMaps>,
    /// The area's look file. Everything spawned in the area later takes its
    /// weather too.
    pub look: std::sync::Mutex<Option<Arc<crate::look_file::Look>>>,

    /// The area's remaster data. Everything spawned in the area later is
    /// drawn with its replacements too (`replacement`).
    pub area_data: std::sync::Mutex<Option<Arc<crate::area_data::AreaData>>>,
    /// Per-texture physical VFS/synthetic provenance (`TextureProvenance`) used
    /// by `AssetTexturePool` for zero-hash cross-area texture reuse without
    /// same-name or Studio same-bytes aliasing.
    provenance: std::sync::Mutex<BTreeMap<String, crate::vram_pool::TextureProvenance>>,
}

/// The meshes of a `MeshShelf` by the hash of what they hold.
type Shelved<T> = BTreeMap<[u8; 32], (AssetId<Mesh>, T)>;

/// Meshes by a hash of what they hold, each with a fact about it. An entry
/// keeps no mesh alive.
pub struct MeshShelf<T>(std::sync::Mutex<Shelved<T>>);

impl<T> Default for MeshShelf<T> {
    fn default() -> Self {
        Self(std::sync::Mutex::default())
    }
}

impl<T: Clone> MeshShelf<T> {
    /// The mesh of `key`, while something in the scene still uses it.
    pub fn find(&self, key: &[u8; 32], meshes: &mut dyn Shelf<Mesh>) -> Option<(Handle<Mesh>, T)> {
        let (id, fact) = self.entries().get(key)?.clone();
        Some((meshes.handle_of(id)?, fact))
    }

    /// Remembers `mesh` and forgets the meshes that nothing uses any more.
    pub fn remember(
        &self,
        key: [u8; 32],
        (mesh, fact): (AssetId<Mesh>, T),
        meshes: &mut dyn Shelf<Mesh>,
    ) {
        let mut entries = self.entries();
        entries.retain(|_, (id, _)| meshes.handle_of(*id).is_some());
        entries.insert(key, (mesh, fact));
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, Shelved<T>> {
        (self.0.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A texture's name, its variant and its frame (`SharedImages::images`).
type ImageKey = (String, u8, u16);

/// An image and the texture it was made of.
#[derive(Debug, Clone)]
struct SharedImage {
    id: AssetId<Image>,
    /// The texture's width and height, in texels.
    size: (u32, u32),
    /// The texture whose pixels it takes, when they are not its own
    /// (`TextureFacts::shares`).
    shares: Option<String>,
}

/// A texture's image and, for a flip-book, each frame's image and the rate.
pub type VariantImages = (Handle<Image>, Option<(Vec<Handle<Image>>, f32)>);

impl SharedImages {
    /// Puts `texture` in the place of the stock image uploaded as `name`,
    /// so every mesh drawn with that image shows the new one. False when no
    /// image of that name is loaded.
    pub fn replace(&self, name: &str, texture: &TextureIr, images: &mut Assets<Image>) -> bool {
        let Some(id) = self.id(&(name.to_string(), 0, 0)) else {
            return false;
        };
        if images.get_strong_handle(id).is_none() {
            return false;
        }
        let _ = images.insert(id, material_image(texture));
        crate::vram_pool::record_mutated_image_asset(id);
        true
    }

    /// Replaces every loaded GPU variant (stock `variant = 0`, cutout rescaled
    /// `variant = 1`, and any flipbook frames `frame = 1..=N`) of `name` in
    /// place without recreating entities or meshes. Returns `true` if at least
    /// one active image handle for `name` was updated.
    ///
    /// Textures that share the pixels of `name` change with it. When `name` was
    /// itself drawn with another texture's image and `texture` is a file that no
    /// longer shares it, the image is left to the other texture. The answer is
    /// then `false`, and the next spawn uploads `texture` as an image of its own.
    pub fn replace_variants(
        &self,
        name: &str,
        texture: &TextureIr,
        images: &mut Assets<Image>,
    ) -> bool {
        // A picture that Studio shows in the place of a texture, such as one
        // channel of its `_rm` map, is not a file's: a file's own texture has a
        // sort key, and a companion map has a companion's name.
        let from_file = texture.facts.sort_key.is_some() || name.contains(".kjk_");
        let matching: Vec<(u8, u16, AssetId<Image>)> = {
            let mut known = self.known();
            if from_file {
                known.retain(|(k, ..), image| {
                    k != name || image.shares.is_none() || image.shares == texture.facts.shares
                });
            }
            (known.iter())
                .filter(|((k, ..), _)| k == name)
                .map(|((_, variant, frame), image)| (*variant, *frame, image.id))
                .collect()
        };
        if matching.is_empty() {
            return false;
        }
        let mut updated = false;
        let mut cutout_ir: Option<TextureIr> = None;
        for (variant, frame, id) in matching {
            if images.get_strong_handle(id).is_none() {
                continue;
            }
            let src: &TextureIr = if variant == 1 {
                cutout_ir.get_or_insert_with(|| {
                    rescaled_cutout_ir(texture, crate::surface::PUNCH_THROUGH_CUT)
                })
            } else {
                texture
            };
            let img = if frame == 0 {
                material_image(src)
            } else if let Some(mips) = src.frame_mips.get((frame - 1) as usize) {
                frame_image(src, mips)
            } else {
                continue;
            };
            let _ = images.insert(id, img);
            crate::vram_pool::record_mutated_image_asset(id);
            updated = true;
        }
        if updated && let Ok(mut known) = self.textures.lock() {
            known.remove(name);
        }
        updated
    }

    /// True when at least one variant of `name` is currently loaded in `images`.
    pub fn has_loaded(&self, name: &str, images: &Assets<Image>) -> bool {
        let known = self.known();
        for variant in [0u8, 1u8] {
            if let Some(image) = known.get(&(name.to_string(), variant, 0))
                && images.contains(image.id)
            {
                return true;
            }
        }
        false
    }

    /// The stock (`variant = 0`) image of texture `name`: the one uploaded before when it is
    /// still loaded, else `texture` uploaded now.
    pub fn image(
        &self,
        name: &str,
        texture: &TextureIr,
        images: &mut Assets<Image>,
    ) -> Handle<Image> {
        let key = (name.to_string(), 0, 0);
        if let Some(handle) = self.loaded_for(&key, texture, images) {
            return handle;
        }
        let handle = images.add(self.stock_image(name, texture));
        // A texture whose pixels are gone gets a black image of one texel. The
        // next character with that texture must not find it.
        if texture.has_pixels() {
            self.remember(key, texture, handle.id());
            self.note_unpooled(name, texture, 0, handle.id());
        }
        handle
    }

    /// A new stock image of texture `name`: the one that a loading thread made
    /// (`images_ahead`), else one made of `texture` now.
    fn stock_image(&self, name: &str, texture: &TextureIr) -> Image {
        let ahead = (self.ahead.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(name);
        ahead.unwrap_or_else(|| material_image_named(name, texture))
    }

    /// The image of texture `name` in `variant`. It is the image uploaded before when that one
    /// is still loaded. Otherwise `build` makes the texture and it is uploaded now.
    /// Never caches a 1x1 black fallback so a stripped texture cannot poison future spawns.
    pub fn image_variant<'a>(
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
        let texture = build();
        let has_pixels = texture.has_pixels();
        let handle = images.add(material_image_named(name, &texture));
        if has_pixels {
            self.remember(key, &texture, handle.id());
            self.note_unpooled(name, &texture, variant, handle.id());
        }
        handle
    }

    /// Acquires all flip-book frames of `name`, reusing any frame already
    /// loaded in `SharedImages` instead of uploading duplicate GPU copies.
    pub fn flipbook_images(
        &self,
        name: &str,
        texture: &TextureIr,
        images: &mut Assets<Image>,
    ) -> Option<(Vec<Handle<Image>>, f32)> {
        let (handles, fps, _) = self.flipbook_images_pooled(name, texture, images, None, true)?;
        Some((handles, fps))
    }

    /// Snapshots known `(name, variant, frame) -> AssetId<Image>` entries for
    /// textures in `names` (without area look/weather metadata) so standalone
    /// views such as `gui_scene` can reuse live GPU textures.
    pub fn snapshot_ids(
        &self,
        names: &BTreeSet<String>,
    ) -> BTreeMap<(String, u8, u16), AssetId<Image>> {
        self.known()
            .iter()
            .filter(|((name, _, _), _)| names.contains(name))
            .map(|(key, image)| (key.clone(), image.id))
            .collect()
    }

    /// True when `variant` of `name` (and all of its flip-book frames, if any)
    /// is already loaded in `images`.
    pub fn has_loaded_variant(
        &self,
        name: &str,
        variant: u8,
        texture: &TextureIr,
        images: &mut dyn Shelf<Image>,
    ) -> bool {
        if self
            .loaded(&(name.to_string(), variant, 0), images)
            .is_none()
        {
            return false;
        }
        if let Some((count, _)) = flipbook_rate(texture) {
            return (1..=count as u16).all(|frame| {
                self.loaded(&(name.to_string(), variant, frame), images)
                    .is_some()
            });
        }
        if let Some((_, fps)) = texture.facts.cycle
            && texture.frames > 1
            && fps > 0.0
        {
            return (1..=texture.frames as u16).all(|frame| {
                self.loaded(&(name.to_string(), variant, frame), images)
                    .is_some()
            });
        }
        true
    }

    /// Builds any pending cut-out images queued on this `SharedImages`.
    pub fn fill_cutouts(&self, images: &mut dyn Shelf<Image>) {
        let jobs = std::mem::take(
            &mut *self
                .cutout_jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for (texture, handles) in jobs {
            fill_variant(&texture, true, &handles, images);
        }
    }

    /// Records the pool key of the image `id` of texture `name`, which was
    /// made or handed out without the texture pool
    /// (`vram_pool::record_unpooled_image`).
    fn note_unpooled(&self, name: &str, texture: &TextureIr, variant: u8, id: AssetId<Image>) {
        let builder = crate::vram_pool::ImageBuilder::Material;
        if let Some(key) = self.pool_key(name, texture, variant, 0, builder) {
            crate::vram_pool::record_unpooled_image(id, key);
        }
    }

    fn known(&self) -> std::sync::MutexGuard<'_, BTreeMap<ImageKey, SharedImage>> {
        self.images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The image of `key` when it is still loaded.
    fn loaded(&self, key: &ImageKey, images: &mut dyn Shelf<Image>) -> Option<Handle<Image>> {
        images.handle_of(self.id(key)?)
    }

    fn id(&self, key: &ImageKey) -> Option<AssetId<Image>> {
        self.known().get(key).map(|image| image.id)
    }

    /// The image of `key` when it is still loaded, else the loaded image of the
    /// texture whose pixels `texture` takes. The other's image counts only at
    /// the size of `texture`, since the options can ask for another size for
    /// a head than for a body.
    fn loaded_for(
        &self,
        key: &ImageKey,
        texture: &TextureIr,
        images: &mut dyn Shelf<Image>,
    ) -> Option<Handle<Image>> {
        if let Some(handle) = self.loaded(key, images) {
            return Some(handle);
        }
        let source = (texture.facts.shares.clone()?, key.1, key.2);
        let size = self.known().get(&source)?.size;
        let Some(handle) = self.loaded(&source, images) else {
            // Its image is gone, so the next upload takes its place.
            self.known().remove(&source);
            return None;
        };
        if size != (texture.width, texture.height) {
            return None;
        }
        self.remember(key.clone(), texture, handle.id());
        Some(handle)
    }

    /// Keeps the image of `key`, which was made of `texture`. An image of
    /// another texture's pixels is kept for that texture too, so that it is
    /// found when that one is drawn, and when its file changes.
    fn remember(&self, key: ImageKey, texture: &TextureIr, id: AssetId<Image>) {
        let size = (texture.width, texture.height);
        let shares = texture.facts.shares.clone();
        let mut known = self.known();
        if let Some(source) = &shares {
            known
                .entry((source.clone(), key.1, key.2))
                .or_insert(SharedImage {
                    id,
                    size,
                    shares: None,
                });
        }
        known.insert(key, SharedImage { id, size, shares });
    }

    /// One shared copy of the stock texture `name`. Every material that keeps it holds the same
    /// copy, and the copy goes when the last of them does.
    pub fn texture(&self, name: &str, texture: &TextureIr) -> Arc<TextureIr> {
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

    pub fn queue_cutout(&self, texture: Arc<TextureIr>, handles: VariantImages) {
        self.cutout_jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((texture, handles));
    }

    /// Records the physical provenance of texture `name` (lowercase key).
    pub fn set_provenance(&self, name: &str, provenance: crate::vram_pool::TextureProvenance) {
        self.provenance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name.to_ascii_lowercase(), provenance);
    }

    /// Returns the recorded provenance of texture `name`, if known.
    pub fn provenance_of(&self, name: &str) -> Option<crate::vram_pool::TextureProvenance> {
        self.provenance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&name.to_ascii_lowercase())
            .cloned()
    }

    /// Clones the full provenance table (used by `play::compose`).
    pub fn clone_provenance(&self) -> BTreeMap<String, crate::vram_pool::TextureProvenance> {
        self.provenance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Merges `map` into this `SharedImages`'s provenance table.
    pub fn adopt_provenance(&self, map: BTreeMap<String, crate::vram_pool::TextureProvenance>) {
        self.provenance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(map);
    }

    /// Pre-seeds an already-uploaded image `id` of `texture` for
    /// `(name, variant, frame)` (used when `spawn_scene` adopts handles
    /// pre-uploaded by `CellUploadQueue`).
    pub fn seed_handle(
        &self,
        (name, texture): (&str, &TextureIr),
        variant: u8,
        frame: u16,
        id: AssetId<Image>,
    ) {
        self.remember((name.to_string(), variant, frame), texture, id);
    }

    /// Builds a `TexturePoolKey` for `name` if provenance is known and
    /// `texture` has real pixels. A texture that takes the pixels of another
    /// one (`TextureFacts::shares`) has the key of that one, since both draw
    /// one image.
    pub fn pool_key(
        &self,
        name: &str,
        texture: &TextureIr,
        variant: u8,
        frame: u16,
        builder: crate::vram_pool::ImageBuilder,
    ) -> Option<crate::vram_pool::TexturePoolKey> {
        if !crate::vram_pool::texture_ir_has_pixels(texture) {
            return None;
        }
        let name = texture.facts.shares.as_deref().unwrap_or(name);
        let provenance = self.provenance_of(name)?;
        Some(crate::vram_pool::TexturePoolKey {
            name: name.to_ascii_lowercase(),
            provenance,
            variant,
            frame,
            builder,
            blocks_on_gpu: BLOCKS_ON_GPU.load(Ordering::Relaxed),
            fitted_side: texture_side(),
            size: (texture.width, texture.height),
            clamp: texture.facts.clamp,
            aniso: current_anisotropy(),
        })
    }

    /// The images of texture `name` and of its flip-book frames that `pool`
    /// has, with their keys and their bytes.
    pub fn find_in_pool(
        &self,
        (name, texture): (&str, &TextureIr),
        images: &mut dyn Shelf<Image>,
        pool: &mut crate::vram_pool::AssetTexturePool,
    ) -> Vec<(crate::vram_pool::TexturePoolKey, Handle<Image>, usize)> {
        let frames = flipbook_rate(texture).map_or(0, |(count, _)| count as u16);
        let builder = crate::vram_pool::ImageBuilder::Material;
        (0..=frames)
            .filter_map(|frame| {
                let key = self.pool_key(name, texture, 0, frame, builder)?;
                let (handle, bytes) = pool.lookup(&key, images)?;
                Some((key, handle, bytes))
            })
            .collect()
    }

    /// Acquires the stock (`variant = 0`, `frame = 0`) image of `name`,
    /// consulting `pool` (unless `bypass_pool` is set, e.g. in Studio) before
    /// uploading. Returns `(handle, vram_bytes, pool_key_if_static)`.
    pub fn image_pooled(
        &self,
        name: &str,
        texture: &TextureIr,
        images: &mut dyn Shelf<Image>,
        mut pool: Option<&mut crate::vram_pool::AssetTexturePool>,
        bypass_pool: bool,
    ) -> (
        Handle<Image>,
        usize,
        Option<crate::vram_pool::TexturePoolKey>,
    ) {
        let key = (name.to_string(), 0, 0);
        if let Some(handle) = self.loaded_for(&key, texture, images) {
            let bytes = vram_bytes_in(images, handle.id());
            let pkey = (!bypass_pool)
                .then(|| {
                    self.pool_key(
                        name,
                        texture,
                        0,
                        0,
                        crate::vram_pool::ImageBuilder::Material,
                    )
                })
                .flatten();
            // The image may have been made outside the pool (`image`), so
            // the pool may not know it. Its key is kept only then.
            let known = pool
                .as_deref()
                .is_some_and(|pool| pool.key_of(handle.id()).is_some());
            if let Some(pkey) = pkey.as_ref().filter(|_| !known) {
                crate::vram_pool::record_unpooled_image(handle.id(), pkey.clone());
            }
            return (handle, bytes, pkey);
        }
        let pool_key = if bypass_pool {
            None
        } else {
            self.pool_key(
                name,
                texture,
                0,
                0,
                crate::vram_pool::ImageBuilder::Material,
            )
        };
        let has_pixels = texture.has_pixels();
        if let (Some(pool_ref), Some(pkey)) = (pool.as_deref_mut(), pool_key) {
            if let Some((handle, bytes)) = pool_ref.lookup(&pkey, images) {
                self.remember(key, texture, handle.id());
                return (handle, bytes, Some(pkey));
            }
            let img = self.stock_image(name, texture);
            let bytes = crate::vram_pool::image_vram_bytes(&img);
            let handle = images.add(img);
            if has_pixels {
                self.remember(key, texture, handle.id());
                pool_ref.register_live(pkey.clone(), handle.id(), bytes);
                return (handle, bytes, Some(pkey));
            }
            return (handle, bytes, None);
        }
        if bypass_pool && let Some(pool_ref) = pool {
            pool_ref.bypassed += 1;
        }
        let img = self.stock_image(name, texture);
        let bytes = crate::vram_pool::image_vram_bytes(&img);
        let handle = images.add(img);
        if has_pixels {
            self.remember(key, texture, handle.id());
            if !bypass_pool {
                self.note_unpooled(name, texture, 0, handle.id());
            }
        }
        (handle, bytes, None)
    }

    /// Acquires all flip-book frames of `name`, reusing any frame already
    /// loaded in `SharedImages` or `AssetTexturePool` (fixing the per-Spawner
    /// flipbook re-upload path).
    #[allow(clippy::type_complexity)]
    pub fn flipbook_images_pooled(
        &self,
        name: &str,
        texture: &TextureIr,
        images: &mut dyn Shelf<Image>,
        mut pool: Option<&mut crate::vram_pool::AssetTexturePool>,
        bypass_pool: bool,
    ) -> Option<(
        Vec<Handle<Image>>,
        f32,
        Vec<(
            Option<crate::vram_pool::TexturePoolKey>,
            Handle<Image>,
            usize,
        )>,
    )> {
        let (frame_count, fps) = flipbook_rate_for(Some(self), name, 0, texture, images)?;
        let mut handles = Vec::with_capacity(frame_count);
        let mut recorded = Vec::with_capacity(frame_count);
        for idx in 0..frame_count {
            let frame_num = (idx + 1) as u16;
            let key = (name.to_string(), 0, frame_num);
            if let Some(handle) = self.loaded_for(&key, texture, images) {
                let bytes = vram_bytes_in(images, handle.id());
                let pkey = (!bypass_pool)
                    .then(|| {
                        self.pool_key(
                            name,
                            texture,
                            0,
                            frame_num,
                            crate::vram_pool::ImageBuilder::Material,
                        )
                    })
                    .flatten();
                recorded.push((pkey, handle.clone(), bytes));
                handles.push(handle);
                continue;
            }
            let mips = texture.frame_mips.get(idx)?;
            let frame_has_pixels =
                !mips.is_empty() && !mips[0].is_empty() && texture.width > 0 && texture.height > 0;
            let pkey = if bypass_pool {
                None
            } else {
                self.pool_key(
                    name,
                    texture,
                    0,
                    frame_num,
                    crate::vram_pool::ImageBuilder::Material,
                )
            };
            if let (Some(pool_ref), Some(pk)) = (pool.as_deref_mut(), pkey) {
                if let Some((handle, bytes)) = pool_ref.lookup(&pk, images) {
                    self.remember(key, texture, handle.id());
                    recorded.push((Some(pk), handle.clone(), bytes));
                    handles.push(handle);
                    continue;
                }
                let img = frame_image(texture, mips);
                let bytes = crate::vram_pool::image_vram_bytes(&img);
                let handle = images.add(img);
                if frame_has_pixels {
                    self.remember(key, texture, handle.id());
                    pool_ref.register_live(pk.clone(), handle.id(), bytes);
                    recorded.push((Some(pk), handle.clone(), bytes));
                } else {
                    recorded.push((None, handle.clone(), bytes));
                }
                handles.push(handle);
                continue;
            }
            let img = frame_image(texture, mips);
            let bytes = crate::vram_pool::image_vram_bytes(&img);
            let handle = images.add(img);
            if frame_has_pixels {
                self.remember(key, texture, handle.id());
            }
            recorded.push((None, handle.clone(), bytes));
            handles.push(handle);
        }
        Some((handles, fps, recorded))
    }
}

/// The bytes on the graphics card of the image `id`, which `images` has.
fn vram_bytes_in(images: &dyn Shelf<Image>, id: AssetId<Image>) -> usize {
    let own = images.get(id).map(crate::vram_pool::image_vram_bytes);
    own.or_else(|| images.lent_bytes(id)).unwrap_or(0)
}

/// Public helper exposing [`frame_image`] for `CellUploadQueue` early flipbook
/// staging.
pub fn flipbook_frame_image(texture: &TextureIr, mips: &[Vec<u8>]) -> Image {
    frame_image(texture, mips)
}

/// Public helper exposing [`flipbook_rate`] for `CellUploadQueue`.
pub fn texture_flipbook_rate(texture: &TextureIr) -> Option<(usize, f32)> {
    flipbook_rate(texture)
}

/// A flip-book texture's frame count and rate, as `flipbook_images` reads
/// them. None for a texture of one frame.
fn flipbook_rate(texture: &TextureIr) -> Option<(usize, f32)> {
    let (_, fps) = texture.facts.cycle?;
    (texture.frame_mips.len() > 1 && fps > 0.0).then_some((texture.frame_mips.len(), fps))
}

/// Like [`flipbook_rate`], also matching a pixel-stripped flip-book when every
/// frame `1..=texture.frames` is already live in `shared`.
fn flipbook_rate_for(
    shared: Option<&SharedImages>,
    name: &str,
    variant: u8,
    texture: &TextureIr,
    images: &mut dyn Shelf<Image>,
) -> Option<(usize, f32)> {
    if let Some(rate) = flipbook_rate(texture) {
        return Some(rate);
    }
    let (_, fps) = texture.facts.cycle?;
    if texture.frames <= 1 || fps <= 0.0 {
        return None;
    }
    let shared = shared?;
    let all_loaded = (1..=texture.frames as u16).all(|frame| {
        shared
            .loaded(&(name.to_string(), variant, frame), images)
            .is_some()
    });
    all_loaded.then_some((texture.frames, fps))
}

/// The images of texture `name` in `variant`, and of its flip-book frames.
/// Each one still loaded in `shared` is taken from there. Each other one is
/// only reserved, and the second value is true. `fill_variant` builds those.
pub fn reserve_variant(
    shared: Option<&SharedImages>,
    (name, texture): (&str, &TextureIr),
    variant: u8,
    images: &mut dyn Shelf<Image>,
) -> (VariantImages, bool) {
    let rate = flipbook_rate_for(shared, name, variant, texture, images);
    let mut pending = false;
    let mut take = |frame: u16| {
        let key = (name.to_string(), variant, frame);
        if let Some(handle) = shared.and_then(|shared| shared.loaded_for(&key, texture, images)) {
            return handle;
        }
        pending = true;
        let handle = images.reserve();
        if let Some(shared) = shared {
            shared.remember(key, texture, handle.id());
        }
        handle
    };
    let base = take(0);
    let frames = rate.map(|(count, fps)| ((1..=count as u16).map(&mut take).collect(), fps));
    ((base, frames), pending)
}

/// Uploads `texture` into each image of `handles` that is not loaded yet.
/// With `rescale`, the texture's mips are rescaled for cut-outs first
/// (`rescaled_cutout_ir`). Nothing is rescaled when every image is loaded.
pub fn fill_variant(
    texture: &TextureIr,
    rescale: bool,
    (base, frames): &VariantImages,
    images: &mut dyn Shelf<Image>,
) {
    let frames = frames
        .as_ref()
        .map_or(&[][..], |(frames, _)| frames.as_slice());
    if images.has(base.id()) && frames.iter().all(|frame| images.has(frame.id())) {
        return;
    }
    if !texture.has_pixels() {
        if !images.has(base.id()) {
            images.put(base, material_image(texture));
        }
        for frame in frames {
            if !images.has(frame.id()) {
                images.put(frame, material_image(texture));
            }
        }
        return;
    }
    let texture = match rescale {
        true => Cow::Owned(rescaled_cutout_ir(
            texture,
            crate::surface::PUNCH_THROUGH_CUT,
        )),
        false => Cow::Borrowed(texture),
    };
    if !images.has(base.id()) {
        images.put(base, material_image(&texture));
    }
    for (frame, mips) in frames.iter().zip(&texture.frame_mips) {
        if !images.has(frame.id()) {
            images.put(frame, frame_image(&texture, mips));
        }
    }
}

/// Blades whose weapons were put away (`armory`), by their index in
/// `LiveBlades`: despawned with their meshes before the blades are drawn.
#[derive(Resource, Default)]
pub struct RetiredBlades(pub Vec<usize>);

/// The current area's sRGB fog colour (black when the area has no fog),
/// stored so `rolloff` can adjust `ClearColor` between gamma and linear
/// space when `LightingMode` or `Msaa` changes.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct AreaFogColor(pub [f32; 3]);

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

/// Sizes every camera drawing a headless run's frame 0 by 0 while the frame
/// stands for a minimized window (`size 0 0`), as Bevy sizes the cameras of
/// a minimized window. Bevy then leaves those cameras out of the frame's
/// drawing, and the game's own systems read their size as 0 by 0. When the
/// frame is sized again, every such camera is sized from its image again.
pub fn minimized_frame(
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

/// The time animations read: the clock, or what `anim <seconds>` holds.
pub fn animation_seconds(time: &Time, held: &AnimationTime) -> f32 {
    held.0.unwrap_or_else(|| time.elapsed_secs())
}

/// A clip looping on a model: each track bound to its node's entity and
/// rest pose. A model given one starts out `Unposed`.
#[derive(Component, Debug, Clone)]
#[require(Unposed)]
pub struct Animator {
    unbound: std::sync::Arc<Unbound>,
    scale: f32,
    /// The spawned model's node entities, indexed by `Unbound::tracks`'s node
    /// index. Shared across every clip bound to the same spawned body.
    nodes: std::sync::Arc<[Entity]>,
}

/// A clip's tracks matched to a model's nodes by index, before the model is
/// spawned (`Unbound::bind` takes its node entities).
#[derive(Debug, Clone)]
pub struct Unbound {
    clip: std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    scale: f32,
    /// (node index, rest translation, rest rotation, track index).
    tracks: Vec<(usize, Vec3, Quat, usize)>,
    /// Largest node index referenced by `tracks` (0 when empty).
    max_node: usize,
}

/// A clip's tracks matched to `ir`'s nodes (by name, animated nodes at or
/// under `root_override` or the clip's root, as reone); `None` for a clip that
/// keys none of them. A clip of length 0 is a pose.
pub fn unbound_under(
    ir: &asset_odyssey::model::ModelIr,
    clip: &std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    root_override: Option<&str>,
) -> Option<Unbound> {
    let bound = clip.bind_under(ir, root_override);
    let count = bound.iter().filter(|track| track.is_some()).count();
    if count == 0 {
        return None;
    }
    let mut tracks = Vec::with_capacity(count);
    let mut max_node = 0usize;
    for (index, track) in bound.into_iter().enumerate() {
        let Some(track) = track else {
            continue;
        };
        let node = &ir.nodes[index];
        let [x, y, z, w] = node.rotation;
        max_node = max_node.max(index);
        tracks.push((
            index,
            Vec3::from_array(node.translation),
            Quat::from_xyzw(x, y, z, w),
            track,
        ));
    }
    Some(Unbound {
        clip: clip.clone(),
        scale: ir.animation_scale,
        tracks,
        max_node,
    })
}

/// A clip's tracks matched to `ir`'s nodes (by name, animated nodes at or
/// under the clip's root, as reone); `None` for a clip that keys none of
/// them. A clip of length 0 is a pose.
pub fn unbound(
    ir: &asset_odyssey::model::ModelIr,
    clip: &std::sync::Arc<asset_odyssey::anim::AnimationIr>,
) -> Option<Unbound> {
    unbound_under(ir, clip, None)
}

impl Unbound {
    /// The clip.
    pub(crate) fn clip(&self) -> &std::sync::Arc<asset_odyssey::anim::AnimationIr> {
        &self.clip
    }

    /// Its tracks bound to a shared slice of the spawned model's node entities,
    /// allocating nothing when every track's node index is in range.
    pub fn bind_shared(
        self: &std::sync::Arc<Self>,
        nodes: &std::sync::Arc<[Entity]>,
    ) -> Option<Animator> {
        if self.tracks.is_empty() || nodes.is_empty() {
            return None;
        }
        if self.max_node < nodes.len() {
            return Some(Animator {
                unbound: std::sync::Arc::clone(self),
                scale: self.scale,
                nodes: std::sync::Arc::clone(nodes),
            });
        }
        let mut tracks = Vec::new();
        let mut max_node = 0usize;
        for &(index, rest_t, rest_r, track) in &self.tracks {
            if index < nodes.len() {
                max_node = max_node.max(index);
                tracks.push((index, rest_t, rest_r, track));
            }
        }
        (!tracks.is_empty()).then(|| Animator {
            unbound: std::sync::Arc::new(Unbound {
                clip: self.clip.clone(),
                scale: self.scale,
                tracks,
                max_node,
            }),
            scale: self.scale,
            nodes: std::sync::Arc::clone(nodes),
        })
    }

    /// Its tracks bound to the spawned model's node entities.
    pub fn bind(&self, nodes: &[Entity]) -> Option<Animator> {
        let shared_nodes: std::sync::Arc<[Entity]> = std::sync::Arc::from(nodes);
        std::sync::Arc::new(self.clone()).bind_shared(&shared_nodes)
    }
}

/// Binds a clip that lasts a while to a model's nodes (`unbound`).
pub fn animator(
    placed: &Placed,
    clip: &std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    nodes: &[Entity],
) -> Option<Animator> {
    if clip.length <= 0.0 {
        return None;
    }
    let shared_nodes: std::sync::Arc<[Entity]> = std::sync::Arc::from(nodes);
    std::sync::Arc::new(unbound(&placed.ir, clip)?).bind_shared(&shared_nodes)
}

/// Binds a clip that lasts a while to a shared slice of a model's nodes.
pub fn animator_shared(
    placed: &Placed,
    clip: &std::sync::Arc<asset_odyssey::anim::AnimationIr>,
    nodes: &std::sync::Arc<[Entity]>,
) -> Option<Animator> {
    if clip.length <= 0.0 {
        return None;
    }
    std::sync::Arc::new(unbound(&placed.ir, clip)?).bind_shared(nodes)
}

/// A model whose clip has not yet been drawn posed. A model's nodes are
/// spawned in their rest pose, which for a creature is its bind pose, arms
/// out in an A. `animate` poses a model only once it is spawned, and a model
/// spawned in a frame after `animate` ran (a screen's 3D view) used to be
/// drawn for that one frame in its rest pose (issue 1307). `animate` notes
/// here each model it poses, and `first_pose` poses the others before the
/// frame's transforms are propagated.
#[derive(Component, Default)]
pub struct Unposed {
    posed: bool,
}

/// The seconds into its clip a model is posed at: the animations' clock
/// (`animation_seconds`), slowed by the loose view's slow motion.
fn clip_seconds(time: &Time, held: &AnimationTime, slow: Option<&crate::loose_view::Slow>) -> f32 {
    animation_seconds(time, held) / slow.map_or(1.0, |slow| slow.0.max(0.01))
}

/// A clip's pose, as reone computes it: position = rest + scale × key, the
/// orientation the key's; nodes without a key keep their rest pose.
pub fn animate(
    time: Res<Time>,
    held: Res<AnimationTime>,
    slow: Option<Res<crate::loose_view::Slow>>,
    mut animators: Query<(&Animator, Option<&mut Unposed>), Without<DormantCell>>,
    mut transforms: Query<&mut Transform>,
) {
    let seconds = clip_seconds(&time, &held, slow.as_deref());
    for (animator, unposed) in &mut animators {
        animator.pose(animator.looped(seconds), &mut transforms);
        if let Some(mut unposed) = unposed {
            unposed.posed = true;
        }
    }
}

/// Each model given a clip after `animate` ran this frame, posed by its clip
/// at the same moment `animate` would have posed it, so that no model is
/// drawn in its rest pose. A model `animate` posed this frame is left as it
/// is. Runs before the transforms are propagated, and before the play view
/// poses its creatures, so its pose is theirs only where it was before. A
/// model in a hidden streamed cell (`DormantCell`) keeps its mark until the
/// cell is shown, as `animate` leaves it alone until then.
pub fn first_pose(
    mut commands: Commands,
    time: Res<Time>,
    held: Res<AnimationTime>,
    slow: Option<Res<crate::loose_view::Slow>>,
    unposed: Query<(Entity, Option<&Animator>, &Unposed), Without<DormantCell>>,
    mut transforms: Query<&mut Transform>,
) {
    let seconds = clip_seconds(&time, &held, slow.as_deref());
    for (entity, animator, unposed) in &unposed {
        if let Some(animator) = animator
            && !unposed.posed
        {
            animator.pose(animator.looped(seconds), &mut transforms);
        }
        commands.entity(entity).try_remove::<Unposed>();
    }
}

impl Animator {
    fn bindings(&self) -> impl Iterator<Item = (Entity, Vec3, Quat, usize)> + '_ {
        self.unbound
            .tracks
            .iter()
            .filter_map(|&(index, rest_t, rest_r, track)| {
                Some((*self.nodes.get(index)?, rest_t, rest_r, track))
            })
    }

    /// This animator with its position keys times `scale` instead of the
    /// model's animation scale (reone plays a cutscene's stunt clips at 1).
    pub(crate) fn at_scale(self, scale: f32) -> Animator {
        Animator { scale, ..self }
    }

    /// The clip's name.
    pub(crate) fn name(&self) -> &str {
        &self.unbound.clip.name
    }

    /// The clip's length, seconds.
    pub(crate) fn length(&self) -> f32 {
        self.unbound.clip.length
    }

    /// Where a loop of the clip is `seconds` after it began. A clip of length
    /// 0 is one still pose, such as Darth Malak's own `dead` or a rancor's
    /// `paralyzed`, and is always at its start.
    pub(crate) fn looped(&self, seconds: f32) -> f32 {
        match self.length() {
            length if length > 0.0 => seconds % length,
            _ => 0.0,
        }
    }

    /// Whether the clip poses node `node`.
    #[cfg(feature = "probes")]
    pub(crate) fn poses(&self, node: Entity) -> bool {
        self.bindings().any(|(entity, ..)| entity == node)
    }

    /// The clip it plays.
    pub fn clip(&self) -> &std::sync::Arc<asset_odyssey::anim::AnimationIr> {
        &self.unbound.clip
    }

    /// How long a clip takes over from the one before it (seconds): its
    /// own transition time, else a quarter of a second (our
    /// chosen blend time for a clip that names none).
    pub(crate) fn transition(&self) -> f32 {
        if self.unbound.clip.transition > 0.0 {
            self.unbound.clip.transition
        } else {
            0.25
        }
    }

    /// A bound node's place and turn `at` seconds in.
    fn local(&self, at: f32, (rest_t, rest_r, track): (Vec3, Quat, usize)) -> (Vec3, Quat) {
        let (place, [x, y, z, w]) = self.unbound.clip.local(
            Some(track),
            (rest_t.to_array(), rest_r.to_array()),
            self.scale,
            at,
        );
        (Vec3::from_array(place), Quat::from_xyzw(x, y, z, w))
    }

    /// The clip's name, as `model_fx` keys it (lowercase).
    pub(crate) fn clip_name(&self) -> String {
        self.unbound.clip.name.to_ascii_lowercase()
    }

    /// Poses the bound nodes as the clip has them `at` seconds in.
    pub fn pose(&self, at: f32, transforms: &mut impl Transforms) {
        for (entity, rest_t, rest_r, track) in self.bindings() {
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
            for (entity, rest_t, rest_r, track) in animator.bindings() {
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

    /// Poses a mouth as `lip` has it `at` seconds in, this clip being the
    /// `talk` clip. The clip has one still pose for each shape, so the mouth
    /// goes straight from one shape's pose to the next one's. It never plays
    /// the poses that lie between the two in the clip.
    pub fn speak(&self, lip: &Lip, at: f32, transforms: &mut impl Transforms) {
        let (from, to, toward) = lip.shapes_at(at);
        let pose = |shape: u8| (f32::from(shape) * SHAPE_SECONDS).min(self.length());
        self.pose_from(pose(to), (self, pose(from)), toward, transforms);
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
        for (entity, rest_t, rest_r, track) in self.bindings() {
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
        for (entity, rest_t, rest_r, track) in self.bindings() {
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
    pub fn rest(&self, transforms: &mut impl Transforms) {
        for (entity, rest_t, rest_r, _) in self.bindings() {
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

/// Seconds into a repeating period (the time itself when there is none).
pub fn within(seconds: f32, period: f32) -> f32 {
    if period > 0.0 {
        seconds % period
    } else {
        seconds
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
pub fn odyssey_mesh(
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

/// A mesh of quads. An empty one is given a single degenerate quad: Bevy's
/// mesh allocator logs use-after-free errors for meshes that go empty.
pub fn blade_mesh(mut positions: Vec<[f32; 3]>, mut uvs: Vec<[f32; 2]>) -> Mesh {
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

/// `blade_mesh` with vertex colours; never empty: an invisible quad keeps
/// the mesh allocated.
pub fn coloured_quads(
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

/// The viewer's vertical field of view until a `camera` command sets one:
/// the camera styles' first.
const FOV_DEGREES: f32 = crate::viewer::DEFAULT_VIEW_ANGLE;

/// Eye height above the entry point, metres.
pub(crate) const EYE_HEIGHT: f32 = crate::cast::HEAD_M;

/// The scene camera's near clip plane (metres); its far one is Bevy's.
const NEAR_M: f32 = 0.05;

/// The loaded area's far plane, in metres: Bevy's 1,000 m, unless the
/// area's look file sets its own (`look_file::Look::view_far`).
pub(crate) static AREA_FAR: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1000.0_f32.to_bits());

/// A copy of `texture` whose mip levels' alpha is scaled up (by at most 2.5
/// times) so each level keeps the first level's coverage at the alpha test
/// `cut`.
pub fn rescaled_cutout_ir(texture: &TextureIr, cut: f32) -> TextureIr {
    let mut rescaled = texture.clone();
    rescaled.rescale_alpha_mips_for_coverage(cut, 2.5);
    rescaled
}

/// The room whose walkable floor is topmost at (x, y), as reone's elevation
/// test finds it (a ray cast down from high above; the nearest hit wins).
pub fn room_at(rooms: &[RoomView], x: f32, y: f32) -> Option<usize> {
    floor_at(rooms, x, y).map(|(index, _)| index)
}

/// The room whose walkable floor lies under `at` in Z, preferring the
/// vertical band `[at.z - 4.0, at.z + 0.5]` (matching `FightRooms::room_of`)
/// and falling back to the highest floor at or below `at.z + 0.5` for high
/// cameras (pulled-back orbits, tall rooms, cutscene cameras), so multi-story
/// areas (e.g. `101per`, overlapping decks) never pick an upper floor overhead.
pub fn room_at_z(rooms: &[RoomView], at: Vec3) -> Option<usize> {
    floor_at_z(rooms, at).map(|(index, _)| index)
}

/// That room and its floor's height under `at`: prefers `[at.z - 4.0, at.z + 0.5]`,
/// then falls back to the highest floor at or below `at.z + 0.5`.
pub(crate) fn floor_at_z(rooms: &[RoomView], at: Vec3) -> Option<(usize, f32)> {
    const BELOW: f32 = 4.0;
    const ABOVE: f32 = 0.5;
    floor_at_band(rooms, at.x, at.y, Some((at.z - BELOW, at.z + ABOVE)))
        .or_else(|| floor_at_band(rooms, at.x, at.y, Some((f32::NEG_INFINITY, at.z + ABOVE))))
}

/// That room and its floor's height there.
pub(crate) fn floor_at(rooms: &[RoomView], x: f32, y: f32) -> Option<(usize, f32)> {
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
pub fn find_controlled(
    scene: PrimaryScene,
    origin: Option<Res<RenderOrigin>>,
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    seat: Option<Res<crate::sim_host::OwnSeat>>,
    cameras: Query<&Transform, crate::lifecycle_view::SceneCamera>,
    (mut at, mut room): (ResMut<ControlledAt>, ResMut<ControlledRoom>),
) {
    let Some(loaded) = scene.get() else { return };
    let rooms = &loaded.rooms;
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
        let eye = to_game_world(cameras.iter().next()?.translation, origin.as_deref());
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

/// Shows the rooms `Culling::room_visible` shows from the camera: its
/// room's VIS, the rooms only seen (skies, backdrops), and in an area with
/// fog the rooms near enough that the fog leaves something of them. Of
/// those, the occlusion queries leave out the rooms hidden behind walls and
/// closed doors (`room_queries`). The frustum culling of each mesh then
/// draws only those in view.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn cull_rooms(
    scene: PrimaryScene,
    (origin, frames): (Option<Res<RenderOrigin>>, Option<Res<ActiveFrameResolver>>),
    cameras: Query<(Ref<Transform>, &bevy::camera::primitives::Frustum), With<FlyCamera>>,
    mut rooms: Query<(&RoomOf, &mut Visibility, Option<&CellMember>), Without<DormantCell>>,
    (mut culling, controlled, minigame): (
        ResMut<Culling>,
        Res<ControlledRoom>,
        Option<Res<crate::minigame_view::MinigameView>>,
    ),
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
    let (Some(loaded), Ok((camera, frustum))) = (scene.get(), cameras.single()) else {
        occlusion.stop();
        return;
    };
    let primary_cell = scene.cell();
    let all = &loaded.rooms;
    if all.is_empty() {
        occlusion.stop();
        return;
    }
    let default_origin = RenderOrigin::default();
    let origin_ref = origin.as_deref().unwrap_or(&default_origin);
    let default_frames = ActiveFrameResolver::default();
    let frames_ref = frames.as_deref().unwrap_or(&default_frames);
    let root_xf = scene
        .entry()
        .and_then(|entry| cell_root_xform(entry.frame, entry.origin_mm, origin_ref, frames_ref))
        .unwrap_or(CellRootXform::IDENTITY);
    // Module-local game-space eye (exact `f32` relative to the primary cell's
    // rigid Bevy root) so `RoomView.floor` and `Culling.bounds` match even
    // when `entry.origin_mm != [0, 0, 0]` or `RenderOrigin` has rebased (`Seam 1`).
    let eye = root_xf.to_cell_local_game(camera.translation);
    // `find_controlled` runs before this system, so `controlled` already holds
    // the new scene's room; skip `see_controlled` only while the scene itself
    // just changed and `culling.picked` is being rebuilt.
    let controlled_moved = !scene.is_changed() && culling.see_controlled(controlled.0, all.len());
    let minigame = minigame.is_some_and(|view| view.is_drawn());
    let every_room_changed = culling.show_every_room(minigame);
    let moved = camera.is_changed()
        || controlled_moved
        || every_room_changed
        || culling.picked.len() != all.len();
    let current = moved.then(|| culling.eye_rooms(all, eye));
    culling.picked_at = Some((camera.translation, camera.rotation));
    let mut picked_changed = false;
    if let Some(current) = &current {
        let from = culling.shown_from(current.clone());
        let picked = culling.pick(all, from.as_deref(), eye, fog_far(loaded));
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
        show_rooms(&mut rooms, &shown, primary_cell);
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
fn fog_far(scene: &LoadedScene) -> f32 {
    scene.fog.as_ref().map_or(f32::INFINITY, |fog| fog.far)
}

/// Shows each room whose flag in `shown` is set and hides the others. A
/// room past the end of `shown` shows.
fn show_rooms(
    rooms: &mut Query<(&RoomOf, &mut Visibility, Option<&CellMember>), Without<DormantCell>>,
    shown: &[bool],
    primary_cell: Option<RenderCell>,
) {
    for (room, mut visibility, member) in rooms {
        if let (Some(primary), Some(member)) = (primary_cell, member)
            && member.0 != primary
        {
            continue;
        }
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
pub fn add_cut_culling(app: &mut App) {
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
    scene: PrimaryScene,
    (origin, frames): (Option<Res<RenderOrigin>>, Option<Res<ActiveFrameResolver>>),
    cameras: Query<&Transform, With<FlyCamera>>,
    mut rooms: Query<(&RoomOf, &mut Visibility, Option<&CellMember>), Without<DormantCell>>,
    mut culling: ResMut<Culling>,
) {
    let (Some(loaded), Ok(camera)) = (scene.get(), cameras.single()) else {
        return;
    };
    let primary_cell = scene.cell();
    let all = &loaded.rooms;
    let now = (camera.translation, camera.rotation);
    let cut = (culling.picked_at).is_some_and(|before| crate::room_queries::is_cut(before, now));
    if !cut || all.is_empty() || culling.picked.len() != all.len() {
        return;
    }
    let default_origin = RenderOrigin::default();
    let origin_ref = origin.as_deref().unwrap_or(&default_origin);
    let default_frames = ActiveFrameResolver::default();
    let frames_ref = frames.as_deref().unwrap_or(&default_frames);
    let root_xf = scene
        .entry()
        .and_then(|entry| cell_root_xform(entry.frame, entry.origin_mm, origin_ref, frames_ref))
        .unwrap_or(CellRootXform::IDENTITY);
    // Module-local game-space eye (exact `f32` relative to the primary cell's
    // rigid Bevy root) so `RoomView.floor` and `Culling.bounds` match even
    // when `entry.origin_mm != [0, 0, 0]` or `RenderOrigin` has rebased (`Seam 1`).
    let eye = root_xf.to_cell_local_game(camera.translation);
    let current = culling.eye_rooms(all, eye);
    let from = culling.shown_from(current.clone());
    let picked = culling.pick(all, from.as_deref(), eye, fog_far(loaded));
    culling.picked_at = Some(now);
    if picked != culling.picked {
        log_picked(
            room_names(all, current.as_deref()).as_deref(),
            &picked,
            true,
        );
    }
    if picked != culling.shown {
        show_rooms(&mut rooms, &picked, primary_cell);
    }
    culling.shown.clone_from(&picked);
    culling.picked = picked;
}

/// The scene's 3D camera given way back to the main menu's `Camera2d` (mirror
/// of `scene_camera::replace_camera`), preserving any headless render target.
pub(crate) fn restore_menu_camera(world: &mut World) {
    let old: Vec<(Entity, Option<RenderTarget>)> = world
        .query_filtered::<(Entity, Option<&RenderTarget>), Or<(
            With<FlyCamera>,
            With<crate::pipelines::PrewarmCamera>,
            With<crate::pipelines::MenuPrewarmCamera>,
        )>>()
        .iter(world)
        .map(|(entity, target)| (entity, target.cloned()))
        .collect();
    let target = old.first().and_then(|(_, target)| target.clone());
    for (entity, _) in old {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    let has_menu_camera = world
        .query_filtered::<Entity, With<Camera2d>>()
        .iter(world)
        .next()
        .is_some();
    if !has_menu_camera {
        let mut camera = world.spawn((Camera2d, CompositingSpace::Srgb));
        if let Some(target) = target {
            camera.insert(target);
        }
    }
}

/// Tears down the loaded 3D scene, despawns all `SceneEntity`s, restores the
/// menu camera, and resets the scene's and the lighting's state on return to
/// the menu. The rendering hub resets its own caches after it
/// (`teardown::Step::Scene`).
pub fn uninstall(world: &mut World) {
    if let Some(mut active) = world.get_resource_mut::<ActiveScenes>() {
        active.clear_all();
        let next_rev = active.primary_rev();
        if let Some(mut rev) = world.get_resource_mut::<PrimarySceneRev>() {
            rev.0 = next_rev;
        }
    }
    if let Some(mut origin) = world.get_resource_mut::<RenderOrigin>() {
        origin.reset();
    }
    let entities: Vec<Entity> = world
        .query_filtered::<Entity, With<SceneEntity>>()
        .iter(world)
        .collect();
    for entity in entities {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    restore_menu_camera(world);
    crate::teardown::run(world, crate::teardown::Step::SceneEffects);
    crate::room_queries::uninstall(world);
    world.insert_resource(ClearColor(Color::BLACK));
    world.insert_resource(AreaFogColor([0.0; 3]));
    if let Some(mut r) = world.get_resource_mut::<Culling>() {
        *r = Culling::default();
    }
    if let Some(mut r) = world.get_resource_mut::<ControlledRoom>() {
        *r = ControlledRoom::default();
    }
    if let Some(mut r) = world.get_resource_mut::<ControlledAt>() {
        *r = ControlledAt::default();
    }
    if let Some(mut r) = world.get_resource_mut::<SceneLights>() {
        *r = SceneLights::default();
    }
    if let Some(mut r) = world.get_resource_mut::<CarriedLights>() {
        *r = CarriedLights::default();
    }
    if let Some(mut r) = world.get_resource_mut::<BodyLights>() {
        *r = BodyLights::default();
    }
    if let Some(mut r) = world.get_resource_mut::<BladeLights>() {
        *r = BladeLights::default();
    }
    if let Some(mut r) = world.get_resource_mut::<LiveBlades>() {
        *r = LiveBlades::default();
    }
    if let Some(mut r) = world.get_resource_mut::<DrawnBlades>() {
        *r = DrawnBlades::default();
    }
    if let Some(mut r) = world.get_resource_mut::<RetiredBlades>() {
        *r = RetiredBlades::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::shadows::RoomSurfaces>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::shadows::Casters>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::temporal::TemporalCut>() {
        r.0 = true;
    }
    if let Some(mut r) = world.get_resource_mut::<crate::speed_blur::SpeedBlurActive>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::exposure::ExposureFrame>() {
        *r = Default::default();
    }
    world.remove_resource::<crate::loose_view::Slow>();
    world.remove_resource::<crate::loose_view::Orbit>();
    if let Some(mut ledger) = world.get_resource_mut::<crate::vram_pool::CellVramLedger>() {
        ledger.clear_all();
    }
    if let Some(mut pool) = world.get_resource_mut::<crate::vram_pool::AssetTexturePool>() {
        pool.evict_all_dormant();
    }
}
