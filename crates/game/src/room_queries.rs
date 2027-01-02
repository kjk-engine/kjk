//! Occlusion queries on the rooms the culling would draw, so a room hidden
//! behind walls or a closed door is not drawn (issue 464).
//!
//! The culling (`scene::cull_rooms`) picks the rooms the VIS and the fog
//! show from the camera. Each frame, every one of them that is not exempt
//! is tested on the GPU. Its bounding box, which holds a mod's meshes too
//! (`scene::Culling::drawn_bounds`), is grown by `MARGIN` and drawn
//! against the depth the opaque pass left, without writing anything, inside
//! an occlusion query. The query answers whether any of the box's fragments
//! passed the depth test. The test runs after the opaque pass and before the
//! transparent pass (`main_transparent_pass_3d`), so glass, force fields
//! and other blended surfaces never hide what is behind them. Alpha-tested
//! surfaces write depth only where they are solid, so a grate hides only
//! its bars.
//!
//! wgpu has no conditional drawing, so the answers are read back on the CPU
//! (`map_answers`) and reach the culling one to three frames later. The
//! culling never waits for them. A room keeps its last answer until a newer
//! one arrives, and stays drawn `HOLD` frames after its last visible
//! answer. An answer older than `MAX_AGE` frames hides nothing, so a room
//! is drawn again when the answers stop coming. A room that just started
//! being asked about, and every room after a camera cut, is drawn until an
//! answer for a query made after that moment arrives. After a door opens or
//! closes, every room is drawn for `HOLD` frames and then until fresh
//! answers arrive, so a room seen through a door that starts to open shows
//! at once. A room is exempt, and always drawn, when the eye stands in it or
//! inside its grown box, when it is only seen (a sky or a backdrop), or when
//! its model has no bounds. A room past the first `MAX_QUERIES` asked about
//! is drawn too.
//!
//! A room whose grown box lies outside the camera's view is not asked about,
//! because its box would show no fragment and hide it. It is drawn, and the
//! frustum culling of each mesh skips it. When the camera turns and the room
//! comes into view, it starts being asked about and stays drawn until its
//! first fresh answer.
//!
//! `KJK_ROOM_QUERIES=off` turns the queries off, so the culling draws every
//! room the VIS and the fog pick, as it did before.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use bevy::camera::primitives::{Aabb, Frustum};
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::Core3d;
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CompareFunction, DepthStencilState, LoadOp, MapMode,
    MultisampleState, Operations, PrimitiveState, PrimitiveTopology, RawRenderPipelineDescriptor,
    RawVertexBufferLayout, RawVertexState, RenderPassDepthStencilAttachment, RenderPassDescriptor,
    RenderPipeline, ShaderModule, ShaderModuleDescriptor, ShaderSource, StoreOp, VertexAttribute,
    VertexFormat, VertexStepMode,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, Msaa, ViewDepthStencilTexture};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

/// How far each room's box is grown, in metres, so a room an opening
/// starts to show is asked about a little before it shows.
const MARGIN: f32 = 0.5;

/// How many frames a room stays drawn after its last answer that it is
/// visible, so a room seen through a gap that flickers shut is not popped.
const HOLD: u32 = 15;

/// How many frames old an answer can be and still hide a room. Answers
/// normally arrive two to four frames after their query. They stop coming
/// when a read back fails or the GPU falls behind, and the rooms they hid
/// are then drawn again.
const MAX_AGE: u32 = 30;

/// A camera that moves farther than this in one frame, in metres, has cut
/// to a new view. Every room is then drawn until fresh answers arrive.
const CUT_DISTANCE: f32 = 1.0;

/// A camera that turns farther than this in one frame, in radians, has cut.
const CUT_TURN: f32 = 0.18;

/// Whether a camera that stood at `before` and now stands at `now` has cut
/// to a new view. Each is a place and a turn in Bevy's space. The camera
/// has cut when it moved more than `CUT_DISTANCE` (1 metre) or turned more
/// than `CUT_TURN` (0.18 radians) between the two.
pub(crate) fn is_cut(before: (Vec3, Quat), now: (Vec3, Quat)) -> bool {
    before.0.distance(now.0) > CUT_DISTANCE || before.1.angle_between(now.1) > CUT_TURN
}

/// Minimum angular velocity (radians/frame) that triggers predictive frustum
/// inflation for off-screen rooms.
const ANGULAR_LOOKAHEAD_MIN: f32 = 0.04;

/// Maximum predicted eye advance distance (metres) used to pre-reveal rooms.
const PREDICT_MAX_MOVE: f32 = 3.0;

/// Consecutive frames of zero occlusion before auto-bypass engages in open areas.
const BYPASS_AFTER_FRAMES: u32 = 60;

/// Frames between periodic occlusion re-probes while auto-bypassed.
const BYPASS_REPROBE_FRAMES: u32 = 30;

/// Camera travel distance (metres) that wakes an auto-bypassed occlusion check early.
const BYPASS_MOVE_DIST: f32 = 4.0;

/// How many rooms a frame asks about at most. A room past it is drawn.
const MAX_QUERIES: u32 = 256;

/// How many frames of queries can be in flight at once. It also bounds the
/// answers waiting for the culling.
const SLOTS: usize = 3;

/// The 36 vertices of a box's 12 triangles, two for each of its 6 faces.
/// Each is an index into the box's 8 corners (`corners`).
const BOX_TRIANGLES: [usize; 36] = [
    0, 1, 3, 0, 3, 2, 4, 6, 7, 4, 7, 5, 0, 4, 5, 0, 5, 1, 2, 3, 7, 2, 7, 6, 0, 2, 6, 0, 6, 4, 1, 5,
    7, 1, 7, 3,
];

/// The bytes of one frame's boxes at most, 4 floats for each vertex.
const VERTEX_BYTES: u64 = MAX_QUERIES as u64 * BOX_TRIANGLES.len() as u64 * 16;

const SHADER: &str = "@vertex fn main(@location(0) clip: vec4<f32>) -> @builtin(position) vec4<f32> { return clip; }";

pub struct RoomQueriesPlugin;

impl Plugin for RoomQueriesPlugin {
    fn build(&self, app: &mut App) {
        let answers = Answers::default();
        app.insert_resource(RoomQueries::new(enabled()))
            .insert_resource(answers.clone())
            .init_resource::<QueryBoxes>()
            .add_plugins(ExtractComponentPlugin::<QueryView>::default())
            .add_observer(mark_view);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .insert_resource(answers)
            .init_resource::<QueryGpu>()
            .init_resource::<QueryBoxes>()
            .add_systems(ExtractSchedule, extract_boxes)
            .add_systems(Render, map_answers.in_set(RenderSystems::Cleanup))
            .add_systems(
                Core3d,
                query_rooms
                    .after(main_opaque_pass_3d)
                    .before(main_transparent_pass_3d),
            );
    }
}

fn enabled() -> bool {
    std::env::var("KJK_ROOM_QUERIES").as_deref() != Ok("off")
}

fn auto_bypass_enabled() -> bool {
    static BYPASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BYPASS.get_or_init(|| std::env::var("KJK_ROOM_QUERIES_BYPASS").as_deref() != Ok("off"))
}

/// The box's 8 corners. Bit 0 of a corner's index picks the high x, bit 1
/// the high y and bit 2 the high z.
pub fn corners(low: Vec3, high: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|bits| {
        Vec3::new(
            if bits & 1 == 0 { low.x } else { high.x },
            if bits & 2 == 0 { low.y } else { high.y },
            if bits & 4 == 0 { low.z } else { high.z },
        )
    })
}

/// Marks the scene camera, whose view the rooms are asked about from.
#[derive(Component, Clone, ExtractComponent)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct QueryView;

fn mark_view(add: On<Add<crate::scene::FlyCamera>>, mut commands: Commands) {
    commands.entity(add.entity).insert(QueryView);
}

/// The rooms one frame asks about. Each has its index and its grown box in
/// Bevy's space. `scene` tells one scene's rooms from the next one's.
#[derive(Resource, Default)]
pub(crate) struct QueryBoxes {
    scene: u32,
    frame: u32,
    boxes: Vec<(u16, Vec3, Vec3)>,
}

fn extract_boxes(main: Extract<Res<QueryBoxes>>, mut ours: ResMut<QueryBoxes>) {
    if main.is_changed() {
        ours.scene = main.scene;
        ours.frame = main.frame;
        ours.boxes.clone_from(&main.boxes);
    }
}

/// One frame's answers, as the GPU gave them.
struct Answer {
    scene: u32,
    frame: u32,
    rooms: Vec<u16>,
    visible: Vec<bool>,
}

/// The answers read back and waiting for the culling. The main world and
/// the render world share them.
#[derive(Resource, Clone, Default)]
pub(crate) struct Answers(Arc<Mutex<Vec<Answer>>>);

impl Answers {
    /// Keeps `answer`, dropping the oldest one when `SLOTS` already wait,
    /// so answers no culling takes do not pile up.
    fn push(&self, answer: Answer) {
        let Ok(mut waiting) = self.0.lock() else {
            return;
        };
        if waiting.len() >= SLOTS {
            waiting.remove(0);
        }
        waiting.push(answer);
    }
}

/// Resets room-occlusion queries and clears queued boxes/answers on return to
/// the main menu.
pub(crate) fn uninstall(world: &mut World) {
    if let Some(mut queries) = world.get_resource_mut::<RoomQueries>() {
        queries.reset(&[]);
    }
    if let Some(mut boxes) = world.get_resource_mut::<QueryBoxes>() {
        boxes.boxes.clear();
    }
    if let Some(answers) = world.get_resource::<Answers>()
        && let Ok(mut waiting) = answers.0.lock()
    {
        waiting.clear();
    }
}

/// What the culling knows from the answers, room by room.
#[derive(Resource)]
pub struct RoomQueries {
    on: bool,
    scene: u32,
    frame: u32,
    /// Each room's box grown by `MARGIN`, in game space and in Bevy's
    /// space. `None` for a room without bounds.
    grown: Vec<Option<(Vec3, Vec3)>>,
    boxes: Vec<Option<(Vec3, Vec3)>>,
    /// The camera's place and rotation last frame, to tell a cut and velocities.
    camera: Option<(Vec3, Quat)>,
    /// The eye's position in game space last frame, for corner-entry lookahead.
    prev_eye: Option<Vec3>,
    /// How many more frames count as a cut after a door opened or dynamic occluder moved.
    door_cut: u32,
    /// For each room, the frame it last started being asked about, or the
    /// last cut. An answer to a query made before it cannot hide the room.
    fresh_from: Vec<u32>,
    /// For each room, the frame of the newest answer about it.
    answered: Vec<Option<u32>>,
    /// For each room, the last frame it is drawn for its last visible answer.
    seen_until: Vec<u32>,
    /// Which rooms were asked about last frame.
    asked: Vec<bool>,
    /// The frames between a query and its answer, last time.
    lag: Option<u32>,
    /// Open-area auto-bypass state.
    zero_occluded_streak: u32,
    bypassed: bool,
    bypass_probe_countdown: u32,
    last_bypass_eye: Vec3,
    last_bypass_picked_hash: u64,
    /// Diagnostic counters for `DumpFacts`.
    last_asked_count: u32,
    last_predicted_reveals: u32,
    last_cut_triggers: u32,
}

impl Default for RoomQueries {
    fn default() -> Self {
        Self::new(false)
    }
}

impl RoomQueries {
    fn new(on: bool) -> RoomQueries {
        RoomQueries {
            on,
            scene: 0,
            frame: 0,
            grown: Vec::new(),
            boxes: Vec::new(),
            camera: None,
            prev_eye: None,
            door_cut: 0,
            fresh_from: Vec::new(),
            answered: Vec::new(),
            seen_until: Vec::new(),
            asked: Vec::new(),
            lag: None,
            zero_occluded_streak: 0,
            bypassed: false,
            bypass_probe_countdown: 0,
            last_bypass_eye: Vec3::ZERO,
            last_bypass_picked_hash: 0,
            last_asked_count: 0,
            last_predicted_reveals: 0,
            last_cut_triggers: 0,
        }
    }

    /// Shifts cached Bevy-space room bounding boxes and previous camera pose by
    /// `-shift_bevy` on a `RenderOrigin` rebase so `is_cut` does not false-trigger
    /// and GPU occlusion boxes stay aligned with the shifted scene.
    pub fn shift_origin(&mut self, shift_bevy: Vec3) {
        for (low, high) in self.boxes.iter_mut().flatten() {
            *low -= shift_bevy;
            *high -= shift_bevy;
        }
        if let Some((pos, _)) = &mut self.camera {
            *pos -= shift_bevy;
        }
    }

    /// Cached Bevy-space room occlusion boxes (`None` for rooms without bounds).
    pub fn boxes(&self) -> &[Option<(Vec3, Vec3)>] {
        &self.boxes
    }

    /// Starts a new scene whose rooms have the `bounds` (game space). Every
    /// earlier answer is dropped.
    pub fn reset(&mut self, bounds: &[Option<(Vec3, Vec3)>]) {
        let rooms = bounds.len();
        let margin = Vec3::splat(MARGIN);
        let rotate = crate::scene::game_to_bevy();
        self.scene = self.scene.wrapping_add(1);
        self.grown = (bounds.iter())
            .map(|bounds| bounds.map(|(low, high)| (low - margin, high + margin)))
            .collect();
        self.boxes = (self.grown.iter())
            .map(|grown| {
                grown.map(|(low, high)| {
                    (corners(low, high).iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), c| {
                        let c = rotate * *c;
                        (low.min(c), high.max(c))
                    })
                })
            })
            .collect();
        self.camera = None;
        self.prev_eye = None;
        self.door_cut = 0;
        self.fresh_from = vec![self.frame; rooms];
        self.answered = vec![None; rooms];
        self.seen_until = vec![0; rooms];
        self.asked = vec![false; rooms];
        self.lag = None;
        self.zero_occluded_streak = 0;
        self.bypassed = false;
        self.bypass_probe_countdown = 0;
        self.last_bypass_eye = Vec3::ZERO;
        self.last_bypass_picked_hash = 0;
        self.last_asked_count = 0;
        self.last_predicted_reveals = 0;
        self.last_cut_triggers = 0;
    }

    /// The box each room is asked about (game space), without its `MARGIN`.
    #[cfg(feature = "probes")]
    pub fn asked_bounds(&self) -> Vec<Option<(Vec3, Vec3)>> {
        let margin = Vec3::splat(MARGIN);
        (self.grown.iter())
            .map(|grown| grown.map(|(low, high)| (low + margin, high - margin)))
            .collect()
    }

    /// Whether room `room`'s newest answer hides it this frame.
    fn hides(&self, room: usize) -> bool {
        self.answered[room].is_some_and(|answered| {
            answered >= self.fresh_from[room]
                && self.frame.wrapping_sub(answered) <= MAX_AGE
                && self.seen_until[room] < answered
        })
    }

    fn learn(&mut self, answer: &Answer) {
        for (&room, &seen) in answer.rooms.iter().zip(&answer.visible) {
            let room = usize::from(room);
            if room >= self.answered.len() {
                continue;
            }
            if self.answered[room].is_none_or(|old| answer.frame > old) {
                self.answered[room] = Some(answer.frame);
                if seen {
                    self.seen_until[room] = answer.frame + HOLD;
                }
            }
        }
        self.lag = Some(self.frame.wrapping_sub(answer.frame));
    }
}

fn picked_signature(picked: &[bool], exempt: &[bool]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (&p, &e) in picked.iter().zip(exempt) {
        let byte = (u64::from(p)) | (u64::from(e) << 1);
        hash ^= byte;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn box_contains(low: Vec3, high: Vec3, p: Vec3) -> bool {
    p.cmpge(low).all() && p.cmple(high).all()
}

fn box_distance_sq(low: Vec3, high: Vec3, p: Vec3) -> f32 {
    let clamped = p.clamp(low, high);
    p.distance_squared(clamped)
}

impl RoomQueries {
    #[allow(clippy::too_many_arguments)]
    fn decide_inner(
        &mut self,
        picked: &[bool],
        exempt: &[bool],
        eye: Vec3,
        (camera, frustum): ((Vec3, Quat), &Frustum),
        occluders_changed: bool,
        bypass_allowed: bool,
        boxes_out: &mut Vec<(u16, Vec3, Vec3)>,
    ) -> Vec<bool> {
        self.frame = self.frame.wrapping_add(1);
        let frame = self.frame;
        boxes_out.clear();
        if self.asked.len() != picked.len() {
            return picked.to_vec();
        }
        if occluders_changed {
            self.door_cut = HOLD;
        }
        let ang_vel = self
            .camera
            .map_or(0.0, |(_, turn)| turn.angle_between(camera.1));
        let cut = self.door_cut > 0 || self.camera.is_some_and(|before| is_cut(before, camera));
        if cut {
            self.last_cut_triggers = self.last_cut_triggers.saturating_add(1);
        }
        let ahead = (self.lag.unwrap_or(2).min(6) + 1) as f32;
        let eye_vel = self.prev_eye.map_or(Vec3::ZERO, |prev| eye - prev);
        let eye_advance = (eye_vel * ahead).clamp_length_max(PREDICT_MAX_MOVE);
        let predicted_eye = eye + eye_advance;
        let cam_vel = self.camera.map_or(Vec3::ZERO, |(prev, _)| camera.0 - prev);
        let cam_advance = (cam_vel * ahead).clamp_length_max(PREDICT_MAX_MOVE);

        self.camera = Some(camera);
        self.prev_eye = Some(eye);
        self.door_cut = self.door_cut.saturating_sub(1);

        let picked_hash = picked_signature(picked, exempt);
        if self.bypassed && bypass_allowed && self.on {
            let wake_for_state = occluders_changed
                || cut
                || picked_hash != self.last_bypass_picked_hash
                || eye.distance(self.last_bypass_eye) > BYPASS_MOVE_DIST;
            let wake_for_probe = self.bypass_probe_countdown == 0;
            if !wake_for_state && !wake_for_probe {
                self.bypass_probe_countdown -= 1;
                self.asked.fill(false);
                self.last_asked_count = 0;
                return picked.to_vec();
            }
            self.bypassed = false;
            self.last_bypass_eye = eye;
            self.last_bypass_picked_hash = picked_hash;
            self.zero_occluded_streak = if wake_for_state {
                0
            } else {
                BYPASS_AFTER_FRAMES.saturating_sub(6)
            };
        }

        let mut occluded_count = 0u32;
        let mut asked_count = 0u32;
        let result: Vec<bool> = (0..picked.len())
            .map(|room| {
                let in_eye_now =
                    self.grown[room].is_some_and(|(low, high)| box_contains(low, high, eye));
                let in_eye_pred = self.grown[room]
                    .is_some_and(|(low, high)| box_contains(low, high, predicted_eye));
                let near_corner_peek = eye_advance.length_squared() > 0.04
                    && self.grown[room].is_some_and(|(low, high)| {
                        let reach = eye_advance.length() + MARGIN + 0.5;
                        box_distance_sq(low, high, eye) <= reach * reach
                    });

                let (in_frustum, in_pred_frustum) =
                    self.boxes[room].map_or((false, false), |(low, high)| {
                        let cur = frustum.intersects_obb_identity(&Aabb::from_min_max(low, high));
                        if cur {
                            (true, true)
                        } else {
                            let shift_low = low + (-cam_advance).min(Vec3::ZERO);
                            let shift_high = high + (-cam_advance).max(Vec3::ZERO);
                            let ang_pad = if ang_vel > ANGULAR_LOOKAHEAD_MIN && !cut {
                                let center = (low + high) * 0.5;
                                let dist = center.distance(camera.0);
                                let sweep = (dist * (ang_vel * ahead).min(0.6).tan()).min(12.0);
                                Vec3::splat(sweep)
                            } else {
                                Vec3::ZERO
                            };
                            let pred = frustum.intersects_obb_identity(&Aabb::from_min_max(
                                shift_low - ang_pad,
                                shift_high + ang_pad,
                            ));
                            (false, pred)
                        }
                    });

                let asked = picked[room]
                    && self.on
                    && !exempt[room]
                    && boxes_out.len() < MAX_QUERIES as usize
                    && !in_eye_now
                    && (in_frustum || in_pred_frustum);

                let pred_reveal =
                    !cut && (in_eye_pred || near_corner_peek || (!in_frustum && in_pred_frustum));
                if cut || (asked && !self.asked[room]) || (pred_reveal && self.hides(room)) {
                    if pred_reveal && !cut && self.hides(room) {
                        self.last_predicted_reveals = self.last_predicted_reveals.saturating_add(1);
                    }
                    self.fresh_from[room] = frame;
                }
                self.asked[room] = asked;
                if !asked {
                    return picked[room];
                }
                asked_count += 1;
                if in_frustum && let Some((low, high)) = self.boxes[room] {
                    boxes_out.push((room as u16, low, high));
                }
                if in_eye_pred || near_corner_peek {
                    return true;
                }
                let shown = !self.hides(room);
                if !shown {
                    occluded_count += 1;
                }
                shown
            })
            .collect();

        self.last_asked_count = asked_count;
        if bypass_allowed && self.on && asked_count > 0 && !cut {
            if occluded_count == 0 {
                self.zero_occluded_streak = self.zero_occluded_streak.saturating_add(1);
                if self.zero_occluded_streak >= BYPASS_AFTER_FRAMES {
                    self.bypassed = true;
                    self.bypass_probe_countdown = BYPASS_REPROBE_FRAMES;
                    self.last_bypass_eye = eye;
                    self.last_bypass_picked_hash = picked_hash;
                }
            } else {
                self.zero_occluded_streak = 0;
            }
        } else if occluded_count > 0 || cut {
            self.zero_occluded_streak = 0;
        }
        result
    }
}

/// The culling's use of the occlusion queries (`scene::cull_rooms`).
#[derive(bevy::ecs::system::SystemParam)]
pub struct Occlusion<'w> {
    queries: ResMut<'w, RoomQueries>,
    answers: Res<'w, Answers>,
    boxes: ResMut<'w, QueryBoxes>,
}

impl Occlusion<'_> {
    pub(crate) fn on(&self) -> bool {
        self.queries.on
    }

    pub(crate) fn bypassed(&self) -> bool {
        self.queries.bypassed
    }

    pub(crate) fn asked_count(&self) -> u32 {
        self.queries.last_asked_count
    }

    pub(crate) fn predicted_reveals(&self) -> u32 {
        self.queries.last_predicted_reveals
    }

    pub(crate) fn cut_triggers(&self) -> u32 {
        self.queries.last_cut_triggers
    }

    /// The frames between a query and its answer, last time.
    pub(crate) fn lag(&self) -> Option<u32> {
        self.queries.lag
    }

    /// Stops asking about rooms while the culling has no scene or camera.
    pub(crate) fn stop(&mut self) {
        if !self.boxes.boxes.is_empty() {
            self.boxes.boxes.clear();
        }
    }

    /// Which of the `picked` rooms to draw this frame, and asks about the
    /// rest for the frames to come. `exempt` rooms are always drawn. The
    /// eye at `eye` (game space) draws every room whose grown box holds it.
    /// `camera` is the camera's place and rotation, to tell a cut, and
    /// `frustum` its view. `occluders_changed` is true when a door or
    /// dynamic occluder moved since the last frame.
    pub(crate) fn decide(
        &mut self,
        picked: &[bool],
        exempt: &[bool],
        eye: Vec3,
        camera_frustum: ((Vec3, Quat), &Frustum),
        occluders_changed: bool,
    ) -> Vec<bool> {
        let queries = &mut *self.queries;
        if let Ok(mut waiting) = self.answers.0.lock() {
            for answer in waiting.drain(..) {
                if answer.scene == queries.scene {
                    queries.learn(&answer);
                }
            }
        }
        self.boxes.scene = queries.scene;
        let out = queries.decide_inner(
            picked,
            exempt,
            eye,
            camera_frustum,
            occluders_changed,
            auto_bypass_enabled(),
            &mut self.boxes.boxes,
        );
        self.boxes.frame = queries.frame;
        out
    }
}

/// A slot's state. It is free, or its queries were recorded this frame, or
/// its answers are being read back.
const FREE: u8 = 0;
const RECORDED: u8 = 1;
const READING: u8 = 2;

/// One frame's queries and the buffers their boxes and answers go through.
struct Slot {
    set: wgpu::QuerySet,
    vertices: Buffer,
    resolved: Buffer,
    read: Buffer,
    state: Arc<AtomicU8>,
    scene: u32,
    frame: u32,
    rooms: Vec<u16>,
}

/// The render world's queries. It holds the box pipeline for each sample
/// count and depth format, and the slots in flight.
#[derive(Resource, Default)]
struct QueryGpu {
    shader: Option<ShaderModule>,
    pipelines: Vec<(u32, wgpu::TextureFormat, RenderPipeline)>,
    slots: Vec<Slot>,
    /// The boxes' vertices of the frame being recorded, kept between frames.
    bytes: Vec<u8>,
}

impl QueryGpu {
    fn pipeline(
        &mut self,
        device: &RenderDevice,
        samples: u32,
        format: wgpu::TextureFormat,
    ) -> &RenderPipeline {
        if let Some(index) = (self.pipelines.iter())
            .position(|(count, depth, _)| *count == samples && *depth == format)
        {
            return &self.pipelines[index].2;
        }
        let shader = self.shader.get_or_insert_with(|| {
            device.create_and_validate_shader_module(ShaderModuleDescriptor {
                label: Some("room_queries"),
                source: ShaderSource::Wgsl(SHADER.into()),
            })
        });
        let pipeline = device.create_render_pipeline(&RawRenderPipelineDescriptor {
            label: Some("room_queries"),
            layout: None,
            vertex: RawVertexState {
                module: shader,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                buffers: &[Some(RawVertexBufferLayout {
                    array_stride: 16,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &[VertexAttribute {
                        format: VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    }],
                })],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..default()
            },
            depth_stencil: Some(DepthStencilState {
                format,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: default(),
                bias: default(),
            }),
            multisample: MultisampleState {
                count: samples,
                ..default()
            },
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push((samples, format, pipeline));
        &self.pipelines.last().expect("just pushed").2
    }

    /// A free slot, made when fewer than `SLOTS` exist.
    fn free_slot(&mut self, device: &RenderDevice) -> Option<usize> {
        if let Some(index) =
            (self.slots.iter()).position(|slot| slot.state.load(Ordering::Acquire) == FREE)
        {
            return Some(index);
        }
        if self.slots.len() >= SLOTS {
            return None;
        }
        let bytes = u64::from(MAX_QUERIES) * 8;
        self.slots.push(Slot {
            set: device
                .wgpu_device()
                .create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("room_queries"),
                    ty: wgpu::QueryType::Occlusion,
                    count: MAX_QUERIES,
                }),
            vertices: device.create_buffer(&BufferDescriptor {
                label: Some("room_queries_boxes"),
                size: VERTEX_BYTES,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            resolved: device.create_buffer(&BufferDescriptor {
                label: Some("room_queries_resolved"),
                size: bytes,
                usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&BufferDescriptor {
                label: Some("room_queries_read"),
                size: bytes,
                usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            state: Arc::new(AtomicU8::new(FREE)),
            scene: 0,
            frame: 0,
            rooms: Vec::with_capacity(MAX_QUERIES as usize),
        });
        Some(self.slots.len() - 1)
    }
}

type RoomQueryView<'w> = (
    &'w ExtractedView,
    &'w ExtractedCamera,
    &'w ViewDepthStencilTexture,
    &'w Msaa,
    Option<&'w MainPassResolutionOverride>,
);

/// Draws each asked room's box against the opaque depth inside its own
/// occlusion query, then copies the answers where the CPU can read them.
fn query_rooms(
    view: ViewQuery<RoomQueryView<'_>, With<QueryView>>,
    boxes: Res<QueryBoxes>,
    mut gpu: ResMut<QueryGpu>,
    (device, queue): (Res<RenderDevice>, Res<RenderQueue>),
    mut ctx: RenderContext,
) {
    if boxes.boxes.is_empty() {
        return;
    }
    let (extracted, camera, depth, msaa, resolution) = view.into_inner();
    let viewport = Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution);
    let Some(index) = gpu.free_slot(&device) else {
        return;
    };
    let clip_from_world = extracted.clip_from_world.unwrap_or_else(|| {
        extracted.clip_from_view * extracted.world_from_view.to_matrix().inverse()
    });
    let count = boxes.boxes.len().min(MAX_QUERIES as usize) as u32;
    let gpu = &mut *gpu;
    gpu.bytes.clear();
    for &(_, low, high) in &boxes.boxes[..count as usize] {
        let clip = corners(low, high).map(|corner| clip_from_world * corner.extend(1.0));
        for &corner in &BOX_TRIANGLES {
            for value in clip[corner].to_array() {
                gpu.bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
    let format = depth.texture().format();
    let pipeline = gpu.pipeline(&device, msaa.samples(), format).clone();
    let slot = &mut gpu.slots[index];
    queue.write_buffer(&slot.vertices, 0, &gpu.bytes);
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "room_queries");
    let encoder = ctx.command_encoder();
    {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("room_queries"),
            color_attachments: &[],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: depth.attachment.depth_stencil_views().attachment_view(),
                // Not read only (`None`). wgpu stores a read-only depth all the
                // same, and Vulkan counts that store as a write. wgpu's next
                // barrier waits only for reads, so the write could overlap the
                // change of layout before the transparent surfaces are drawn.
                depth_ops: Some(Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: Some(&slot.set),
            multiview_mask: None,
        });
        if let Some(vp) = &viewport {
            pass.set_viewport(
                vp.physical_position.x as f32,
                vp.physical_position.y as f32,
                vp.physical_size.x as f32,
                vp.physical_size.y as f32,
                vp.depth.start,
                vp.depth.end,
            );
        }
        pass.set_pipeline(&pipeline);
        pass.set_vertex_buffer(0, *slot.vertices.slice(..));
        let per_box = BOX_TRIANGLES.len() as u32;
        for query in 0..count {
            pass.begin_occlusion_query(query);
            pass.draw(query * per_box..(query + 1) * per_box, 0..1);
            pass.end_occlusion_query();
        }
    }
    encoder.resolve_query_set(&slot.set, 0..count, &slot.resolved, 0);
    encoder.copy_buffer_to_buffer(&slot.resolved, 0, &slot.read, 0, u64::from(count) * 8);
    time_span.end(encoder);
    slot.scene = boxes.scene;
    slot.frame = boxes.frame;
    slot.rooms.clear();
    (slot.rooms).extend(boxes.boxes[..count as usize].iter().map(|(room, ..)| *room));
    slot.state.store(RECORDED, Ordering::Release);
}

/// Once the frame is submitted, reads back each slot recorded in it. Any
/// answer that is not zero means visible, because Vulkan's queries are not
/// precise.
fn map_answers(gpu: Res<QueryGpu>, answers: Res<Answers>) {
    for slot in &gpu.slots {
        if slot
            .state
            .compare_exchange(RECORDED, READING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            continue;
        }
        let bytes = slot.rooms.len() as u64 * 8;
        let read = slot.read.clone();
        let state = slot.state.clone();
        let answers = answers.clone();
        let (scene, frame, rooms) = (slot.scene, slot.frame, slot.rooms.clone());
        slot.read
            .slice(..bytes)
            .map_async(MapMode::Read, move |result| {
                if result.is_ok() {
                    let visible = read.slice(..bytes).get_mapped_range().ok().map(|data| {
                        (data.as_chunks::<8>().0.iter())
                            .map(|answer| answer.iter().any(|byte| *byte != 0))
                            .collect()
                    });
                    read.unmap();
                    if let Some(visible) = visible {
                        answers.push(Answer {
                            scene,
                            frame,
                            rooms,
                            visible,
                        });
                    }
                }
                state.store(FREE, Ordering::Release);
            });
    }
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use crate::probe_kit::check;
    use bevy::camera::CameraProjection;

    fn test_frustum(pos: Vec3, rot: Quat) -> Frustum {
        let proj = PerspectiveProjection::default();
        proj.compute_frustum(&GlobalTransform::from(Transform {
            translation: pos,
            rotation: rot,
            scale: Vec3::ONE,
        }))
    }

    // Room 0: current eye room around origin; Room 1: ahead along -Z (Bevy forward)
    let bounds = vec![
        Some((Vec3::new(-5.0, -5.0, -2.0), Vec3::new(5.0, 5.0, 4.0))),
        Some((Vec3::new(-5.0, 10.0, -2.0), Vec3::new(5.0, 20.0, 4.0))),
    ];
    let picked = [true, true];
    let exempt = [true, false];

    // 1. cut_on_fast_turn: 0.20 rad/frame invalidates hidden rooms immediately.
    let mut rq = RoomQueries::new(true);
    rq.reset(&bounds);
    let mut boxes = Vec::new();
    let cam0 = (Vec3::ZERO, Quat::IDENTITY);
    let _ = rq.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam0, &test_frustum(cam0.0, cam0.1)),
        false,
        false,
        &mut boxes,
    );
    let q_frame = rq.frame;
    rq.learn(&Answer {
        scene: rq.scene,
        frame: q_frame,
        rooms: vec![1],
        visible: vec![false],
    });
    let cam_slow = (Vec3::ZERO, Quat::from_rotation_y(0.02));
    let shown_before_cut = rq.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam_slow, &test_frustum(cam_slow.0, cam_slow.1)),
        false,
        false,
        &mut boxes,
    );
    let cam_fast = (Vec3::ZERO, Quat::from_rotation_y(0.22));
    let shown_after_cut = rq.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam_fast, &test_frustum(cam_fast.0, cam_fast.1)),
        false,
        false,
        &mut boxes,
    );
    let c1 = check(
        !shown_before_cut[1] && shown_after_cut[1],
        format!("before={shown_before_cut:?}, after={shown_after_cut:?}"),
    );

    // 2. predicted_eye_entry_wakes_room: moving toward hidden room reveals it before entry.
    let mut rq2 = RoomQueries::new(true);
    rq2.reset(&bounds);
    let _ = rq2.decide_inner(
        &picked,
        &exempt,
        Vec3::new(0.0, 7.0, 0.0),
        (cam0, &test_frustum(cam0.0, cam0.1)),
        false,
        false,
        &mut boxes,
    );
    let f2 = rq2.frame;
    rq2.learn(&Answer {
        scene: rq2.scene,
        frame: f2,
        rooms: vec![1],
        visible: vec![false],
    });
    // Step 0.55 m/frame toward room 1 (grown starts at y = 9.5; ahead = 3 * 0.55 = 1.65 -> 9.20, near corner)
    let _ = rq2.decide_inner(
        &picked,
        &exempt,
        Vec3::new(0.0, 7.55, 0.0),
        (cam0, &test_frustum(cam0.0, cam0.1)),
        false,
        false,
        &mut boxes,
    );
    let shown_peek = rq2.decide_inner(
        &picked,
        &exempt,
        Vec3::new(0.0, 8.10, 0.0),
        (cam0, &test_frustum(cam0.0, cam0.1)),
        false,
        false,
        &mut boxes,
    );
    let c2 = check(shown_peek[1], format!("shown_peek={shown_peek:?}"));

    // 3. dynamic_occluder_change_wakes_room: occluders_changed=true sets door_cut and reveals room.
    let mut rq3 = RoomQueries::new(true);
    rq3.reset(&bounds);
    let _ = rq3.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam0, &test_frustum(cam0.0, cam0.1)),
        false,
        false,
        &mut boxes,
    );
    let f3 = rq3.frame;
    rq3.learn(&Answer {
        scene: rq3.scene,
        frame: f3,
        rooms: vec![1],
        visible: vec![false],
    });
    let shown_hidden = rq3.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam0, &test_frustum(cam0.0, cam0.1)),
        false,
        false,
        &mut boxes,
    );
    let shown_opened = rq3.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam0, &test_frustum(cam0.0, cam0.1)),
        true,
        false,
        &mut boxes,
    );
    let c3 = check(
        !shown_hidden[1] && shown_opened[1] && rq3.door_cut > 0,
        format!(
            "hidden={shown_hidden:?}, opened={shown_opened:?}, door_cut={}",
            rq3.door_cut
        ),
    );

    // 4. open_area_bypass_and_wakeup: 60 frames of 0 occlusion engages bypass and clears boxes;
    // moving > 4 m wakes it back up.
    let mut rq4 = RoomQueries::new(true);
    rq4.reset(&bounds);
    let frustum0 = test_frustum(cam0.0, cam0.1);
    for _ in 0..BYPASS_AFTER_FRAMES {
        let _ = rq4.decide_inner(
            &picked,
            &exempt,
            Vec3::ZERO,
            (cam0, &frustum0),
            false,
            true,
            &mut boxes,
        );
        let f = rq4.frame;
        rq4.learn(&Answer {
            scene: rq4.scene,
            frame: f,
            rooms: vec![1],
            visible: vec![true],
        });
    }
    let bypassed_now = rq4.bypassed;
    let _ = rq4.decide_inner(
        &picked,
        &exempt,
        Vec3::ZERO,
        (cam0, &frustum0),
        false,
        true,
        &mut boxes,
    );
    let boxes_while_bypassed = boxes.len();
    let _ = rq4.decide_inner(
        &picked,
        &exempt,
        Vec3::new(5.0, 0.0, 0.0),
        ((Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY), &frustum0),
        false,
        true,
        &mut boxes,
    );
    let woke_after_move = !rq4.bypassed && !boxes.is_empty();
    let c4 = check(
        bypassed_now && boxes_while_bypassed == 0 && woke_after_move,
        format!(
            "bypassed_now={bypassed_now}, boxes_while_bypassed={boxes_while_bypassed}, woke_after_move={woke_after_move}"
        ),
    );

    vec![
        ("cut_on_fast_turn", c1),
        ("predicted_eye_entry_wakes_room", c2),
        ("dynamic_occluder_change_wakes_room", c3),
        ("open_area_bypass_and_wakeup", c4),
    ]
}
