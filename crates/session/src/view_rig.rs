//! The camera rig and the cursor rules of a mod's combat mode (View ABI v3,
//! PR 5.3).
//!
//! - **The camera rig** (`CameraRig`) is KOTOR's third-person camera. It
//!   orbits the controlled character, zooms with the mouse wheel, and
//!   follows the character smoothly. It stands up to 12 metres away
//!   (`mod_abi::view::MAX_CAMERA_RIG_RADIUS_M`), and walls stop it short. It
//!   looks from behind the character or over the character's shoulder
//!   (`RigView`). The wheel zooms. Q and E, or A and D in KOTOR's own
//!   controls, turn it around the character. Holding the right mouse button
//!   and moving the mouse orbits it. The game steps it by the frame's real
//!   time, so it moves while the game is paused and no game time passes.
//! - **The cursor stack** (`cursor_owner`) decides who has the mouse cursor
//!   each frame. In order: ReShade's overlay, an open menu or the pause
//!   overlay, a conversation, photo mode, a minigame, a view mod's free
//!   cursor, and last the stock locked cursor of the shooter camera.
//! - **The crosshair** (`crosshair_hidden`) hides while a view mod frees
//!   the cursor or while a switchable combat mode is active. It comes back
//!   on the frame either ends.
//! - **Projections and picks** (`ViewCamera`, `pick_world`) answer a view
//!   mod's `project_world_to_screen` and `pick_world_at_cursor`. A pick
//!   skips every object that `mod_abi::view::view_pick_visible` hides, such
//!   as a stealthed enemy or a mine the party has not found, and goes on to
//!   whatever lies behind it.

use sim::hooks::NO_ID;
use sim::hooks::view::{
    MAX_CAMERA_RIG_RADIUS_M, PickCandidate, ViewScreenPoint, WorldPickResult, cursor_mode,
    pick_kind, pick_object_kind, screen_flags, view_pick_visible,
};

use crate::mod_hooks::CameraShot;

/// The nearest the rig comes to the character, in metres.
pub const MIN_DISTANCE_M: f32 = 1.5;
/// The farthest the rig stands from the character, in metres.
pub const MAX_DISTANCE_M: f32 = MAX_CAMERA_RIG_RADIUS_M;
/// Where the rig starts, in metres from the character.
pub const START_DISTANCE_M: f32 = 6.0;
/// How far one notch of the mouse wheel zooms, in metres.
pub const ZOOM_STEP_M: f32 = 0.75;
/// How fast Q and E (or A and D) turn the rig, in degrees per second.
pub const PAN_DEG_PER_SEC: f32 = 120.0;
/// How far the rig orbits for each pixel the mouse moves while the right
/// button is held, in degrees.
pub const ORBIT_DEG_PER_PIXEL: f32 = 0.25;
/// The rig's pitch range in degrees. Positive pitch looks down.
pub const MIN_PITCH_DEG: f32 = -10.0;
pub const MAX_PITCH_DEG: f32 = 75.0;
/// The pitch the rig starts at, looking down on the character.
pub const START_PITCH_DEG: f32 = 25.0;
/// How quickly the rig catches up with where it should be, per second. At
/// 10 per second it covers about 63% of the gap in a tenth of a second.
pub const FOLLOW_RATE: f32 = 10.0;
/// How high above the character's feet the rig looks, in metres.
pub const FOCUS_HEIGHT_M: f32 = 1.4;
/// How far to the side the over-the-shoulder view looks from, in metres.
pub const SHOULDER_M: f32 = 0.6;
/// How quickly the rig turns back behind a moving character, per second,
/// while the player does not orbit it.
pub const BEHIND_RATE: f32 = 2.0;

/// Where the rig looks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RigView {
    /// From behind the character. The rig turns back behind the character
    /// while it moves and the player does not orbit.
    #[default]
    BehindLeader,
    /// From over the character's right shoulder.
    OverShoulder,
}

/// One frame's input to the rig.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RigInput {
    /// Mouse wheel notches this frame. Positive zooms in.
    pub wheel: f32,
    /// The pan keys: -1 turns left, 1 turns right.
    pub pan: f32,
    /// How far the mouse moved this frame, in pixels, while the right
    /// button was held. Zero otherwise.
    pub orbit: [f32; 2],
    /// The controlled character's facing, in degrees.
    pub leader_yaw: f32,
    /// The controlled character moves this frame.
    pub leader_moving: bool,
}

/// The camera rig (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraRig {
    pub view: RigView,
    /// The rig's turn around the character, in degrees.
    pub yaw_deg: f32,
    /// The rig's pitch, in degrees. Positive looks down.
    pub pitch_deg: f32,
    /// How far the rig stands from where it looks, in metres, now.
    pub distance_m: f32,
    /// How far the rig is zooming to, in metres.
    pub target_distance_m: f32,
    /// Where the rig looks, in game space (metres), once it has followed
    /// the character for a frame.
    pub focus_m: Option<[f32; 3]>,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self::new(0.0)
    }
}

/// How much of the remaining way a smooth follow at `rate` closes in `dt`
/// seconds, from 0 to 1. It is close to `1 - e^(-rate * dt)`, and is
/// written with `+ - * /` only, because this crate refuses the platform's
/// `exp` (see the crate's clippy.toml).
fn follow_part(rate: f32, dt: f32) -> f32 {
    let x = (rate * dt).max(0.0);
    1.0 - 1.0 / (1.0 + x + x * x / 2.0)
}

/// `from` moved toward `to` by `follow_part(rate, dt)` of the way.
fn approach(from: f32, to: f32, rate: f32, dt: f32) -> f32 {
    from + (to - from) * follow_part(rate, dt)
}

/// The angle `a - b` in degrees, between -180 and 180.
fn turn(a: f32, b: f32) -> f32 {
    (a - b + 540.0).rem_euclid(360.0) - 180.0
}

impl CameraRig {
    /// A rig behind a character that faces `leader_yaw` degrees.
    pub fn new(leader_yaw: f32) -> Self {
        Self {
            view: RigView::default(),
            yaw_deg: leader_yaw,
            pitch_deg: START_PITCH_DEG,
            distance_m: START_DISTANCE_M,
            target_distance_m: START_DISTANCE_M,
            focus_m: None,
        }
    }

    /// Steps the rig by `real_dt` seconds toward the character standing at
    /// `feet_m`. The game passes the frame's real time, not game time, so
    /// the rig moves while the game is paused.
    pub fn step(&mut self, input: RigInput, feet_m: [f32; 3], real_dt: f32) {
        let dt = if real_dt.is_finite() {
            real_dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        if input.wheel.is_finite() {
            self.target_distance_m = (self.target_distance_m - input.wheel * ZOOM_STEP_M)
                .clamp(MIN_DISTANCE_M, MAX_DISTANCE_M);
        }
        let orbiting = input.orbit != [0.0; 2];
        if input.pan.is_finite() {
            self.yaw_deg -= input.pan.clamp(-1.0, 1.0) * PAN_DEG_PER_SEC * dt;
        }
        if orbiting && input.orbit.iter().all(|n| n.is_finite()) {
            self.yaw_deg -= input.orbit[0] * ORBIT_DEG_PER_PIXEL;
            self.pitch_deg = (self.pitch_deg + input.orbit[1] * ORBIT_DEG_PER_PIXEL)
                .clamp(MIN_PITCH_DEG, MAX_PITCH_DEG);
        } else if self.view == RigView::BehindLeader
            && input.leader_moving
            && input.pan == 0.0
            && input.leader_yaw.is_finite()
        {
            let gap = turn(input.leader_yaw, self.yaw_deg);
            self.yaw_deg += gap * follow_part(BEHIND_RATE, dt);
        }
        self.yaw_deg = self.yaw_deg.rem_euclid(360.0);
        self.distance_m = approach(self.distance_m, self.target_distance_m, FOLLOW_RATE, dt);
        let wanted = [feet_m[0], feet_m[1], feet_m[2] + FOCUS_HEIGHT_M];
        self.focus_m = Some(match self.focus_m {
            Some(focus) => std::array::from_fn(|i| approach(focus[i], wanted[i], FOLLOW_RATE, dt)),
            None => wanted,
        });
    }

    /// The rig's shot: where the camera stands, its angles, and `fov`.
    /// `wall_trace` stops the camera at the first wall between the place
    /// the rig looks at and the camera.
    pub fn shot(
        &self,
        fov: f32,
        wall_trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
    ) -> Option<CameraShot> {
        let focus = self.focus_m?;
        let angles = [self.pitch_deg, self.yaw_deg, 0.0];
        let (forward, right, _) = sim::math::angle_vectors(angles);
        let side = match self.view {
            RigView::BehindLeader => 0.0,
            RigView::OverShoulder => SHOULDER_M,
        };
        let look_at: [f32; 3] = std::array::from_fn(|i| focus[i] + right[i] * side);
        let wanted: [f32; 3] = std::array::from_fn(|i| look_at[i] - forward[i] * self.distance_m);
        Some((wall_trace(look_at, wanted), angles, fov))
    }
}

/// `pos` moved toward `anchor` until it is at most `radius` metres away.
pub fn within_radius(pos: [f32; 3], anchor: [f32; 3], radius: f32) -> [f32; 3] {
    let delta: [f32; 3] = std::array::from_fn(|i| pos[i] - anchor[i]);
    let len = sim::math::dot(delta, delta).sqrt();
    if !len.is_finite() || len <= radius {
        return pos;
    }
    std::array::from_fn(|i| anchor[i] + delta[i] * (radius / len))
}

/// Places a camera rig's shot (from `CameraRig::shot` or a view mod's
/// override while its mode is active). The camera stands at most 12 metres
/// from the controlled character's eyes at `anchor_m`, and walls between
/// them stop it short. The player's aim is recomputed from the placed
/// camera. A conversation, a fixed script camera, watching another player
/// and photo mode keep the game's own shot (`blocked`). A pause does not.
pub fn apply_rig_camera(
    base: (CameraShot, Option<sim::target::Look>),
    rig: CameraShot,
    anchor_m: [f32; 3],
    blocked: bool,
    wall_trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
) -> (CameraShot, Option<sim::target::Look>, bool) {
    let (base_shot, base_aim) = base;
    let (pos, angles, fov) = rig;
    let finite = pos.iter().chain(&angles).all(|n| n.is_finite()) && fov.is_finite();
    if blocked || !finite {
        return (base_shot, base_aim, false);
    }
    let pos = wall_trace(
        anchor_m,
        within_radius(pos, anchor_m, MAX_CAMERA_RIG_RADIUS_M),
    );
    let angles = [angles[0].clamp(-89.0, 89.0), angles[1], 0.0];
    let shot = (pos, angles, fov.clamp(20.0, 120.0));
    let aim = base_aim.map(|_| sim::target::Look {
        from: pos,
        forward: sim::math::angle_vectors(angles).0,
    });
    (shot, aim, true)
}

/// Who has the mouse cursor this frame, from the first in this list to
/// the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorOwner {
    /// ReShade's overlay is open. The cursor is free.
    Overlay,
    /// A menu or the pause overlay is open. The cursor is free.
    OpenUi,
    /// A conversation runs. The cursor is free.
    Dialogue,
    /// Photo mode holds the cursor.
    PhotoMode,
    /// A minigame (swoop racing, the turret game or pazaak) has the cursor.
    Minigame,
    /// A view mod asked for a free cursor while its mode is active.
    ViewMod,
    /// The shooter camera's locked cursor, with the crosshair.
    StockLocked,
}

/// What the cursor stack reads each frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CursorContext {
    pub overlay: bool,
    pub ui_open: bool,
    pub talking: bool,
    pub photo: bool,
    pub minigame: bool,
    /// The cursor mode a view mod asked for this frame
    /// (`mod_abi::view::cursor_mode`), only while its mode is active.
    pub mod_mode: Option<u32>,
    /// The right mouse button is held.
    pub rmb_held: bool,
}

/// Who has the cursor (see `CursorOwner`). A view mod that asks for the
/// locked cursor leaves it with the stock shooter camera.
pub fn cursor_owner(context: CursorContext) -> CursorOwner {
    if context.overlay {
        CursorOwner::Overlay
    } else if context.ui_open {
        CursorOwner::OpenUi
    } else if context.talking {
        CursorOwner::Dialogue
    } else if context.photo {
        CursorOwner::PhotoMode
    } else if context.minigame {
        CursorOwner::Minigame
    } else if context
        .mod_mode
        .is_some_and(|mode| mode != cursor_mode::LOCKED)
    {
        CursorOwner::ViewMod
    } else {
        CursorOwner::StockLocked
    }
}

/// Whether a view mod's cursor is free and shown this frame. A cursor in
/// `FREE_RMB_ORBIT` mode hides and locks while the right mouse button is
/// held, because the mouse then orbits the camera rig.
pub fn mod_cursor_free(context: CursorContext) -> bool {
    cursor_owner(context) == CursorOwner::ViewMod
        && !(context.mod_mode == Some(cursor_mode::FREE_RMB_ORBIT) && context.rmb_held)
}

/// Whether the right mouse button orbits the camera rig this frame.
pub fn rmb_orbits(context: CursorContext) -> bool {
    cursor_owner(context) == CursorOwner::ViewMod
        && context.mod_mode == Some(cursor_mode::FREE_RMB_ORBIT)
        && context.rmb_held
}

/// Whether Jedi Academy's crosshair and the first-person reticle hide: a
/// view mod has a free cursor, or a switchable combat mode is active.
pub fn crosshair_hidden(mod_mode: Option<u32>, mode_active: bool) -> bool {
    mode_active || mod_mode.is_some_and(|mode| mode != cursor_mode::LOCKED)
}

/// Controls preset active while a switchable combat mode is turned on
/// (`docs/rtwp-cleanroom-spec.md` §8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlsPreset {
    /// Original KOTOR PC layout: `W`/`S` forward/back, `A`/`D` camera pan,
    /// `Z`/`C` strafe left/right, `Q`/`E` cycle hostile targets, `LMB+RMB`
    /// forward, `RMB` drag orbit, scroll wheel zoom.
    #[default]
    Classic,
    /// Modern hybrid layout: `W`/`A`/`S`/`D` move & strafe, `RMB` drag orbit,
    /// scroll wheel zoom.
    Modern,
}

impl ControlsPreset {
    /// Parses a persisted `game.controls_preset` value (`"classic"` or `"modern"`).
    pub fn parse(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("modern") {
            Self::Modern
        } else {
            Self::Classic
        }
    }
}

/// One frame's raw control inputs for [`resolve_controls`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClassicControlsInput {
    pub mode_active: bool,
    pub preset: ControlsPreset,
    pub ui_open: bool,
    pub talking: bool,
    pub hud_captured: bool,
    pub move_forward: bool,
    pub move_backward: bool,
    pub move_left: bool,
    pub move_right: bool,
    pub key_z_held: bool,
    pub key_c_held: bool,
    pub key_q_pressed: bool,
    pub key_e_pressed: bool,
    pub lmb_held: bool,
    pub rmb_held: bool,
}

/// Resolved movement, camera pan, and target-cycle outputs from [`resolve_controls`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClassicControlsOutput {
    pub forward: bool,
    pub backward: bool,
    pub strafe_left: bool,
    pub strafe_right: bool,
    /// `-1.0` turns camera left (`A`), `+1.0` turns right (`D`), `0.0` none.
    pub camera_pan: f32,
    /// `-1` cycles to previous hostile (`Q`), `+1` to next hostile (`E`).
    pub target_cycle: i8,
    /// True when Classic KOTOR remapping is active this frame (so stock JA
    /// bindings on `Z`/`C`/`Q`/`E` yield cleanly).
    pub classic_active: bool,
}

/// Translates keyboard and mouse inputs for Classic KOTOR vs Modern `WASD + RMB`
/// while a switchable combat mode is active, leaving stock JA/Advanced controls
/// untouched whenever `mode_active` is false or `preset` is `Modern`.
pub fn resolve_controls(input: ClassicControlsInput) -> ClassicControlsOutput {
    if !input.mode_active
        || input.ui_open
        || input.talking
        || input.preset != ControlsPreset::Classic
    {
        return ClassicControlsOutput {
            forward: input.move_forward,
            backward: input.move_backward,
            strafe_left: input.move_left,
            strafe_right: input.move_right,
            camera_pan: 0.0,
            target_cycle: 0,
            classic_active: false,
        };
    }
    let pan = f32::from(u8::from(input.move_right)) - f32::from(u8::from(input.move_left));
    let mouse_forward = !input.hud_captured && input.lmb_held && input.rmb_held;
    let target_cycle = i8::from(input.key_e_pressed) - i8::from(input.key_q_pressed);
    ClassicControlsOutput {
        forward: input.move_forward || mouse_forward,
        backward: input.move_backward,
        strafe_left: input.key_z_held,
        strafe_right: input.key_c_held,
        camera_pan: pan,
        target_cycle,
        classic_active: true,
    }
}

/// Cycles through visible living hostile targets `(entity_id, distance_m)` ordered
/// nearest-first (with ascending `entity_id` tie-breaking).
///
/// - `step > 0` (`E`): selects the next farther hostile (wrapping to nearest),
///   or the nearest hostile when `current` is absent.
/// - `step < 0` (`Q`): selects the previous hostile (wrapping to farthest),
///   or the farthest hostile when `current` is absent.
/// - `step == 0`: retains `current` if still present in `hostiles`.
pub fn cycle_hostile_target(
    hostiles: &[(u32, f32)],
    current: Option<u32>,
    step: i8,
) -> Option<u32> {
    let mut ordered: Vec<(u32, f32)> = hostiles
        .iter()
        .copied()
        .filter(|(_, dist)| dist.is_finite())
        .collect();
    if ordered.is_empty() {
        return None;
    }
    ordered.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    if step == 0 {
        return current.filter(|id| ordered.iter().any(|(eid, _)| eid == id));
    }
    let len = ordered.len();
    let idx = match current.and_then(|id| ordered.iter().position(|(eid, _)| *eid == id)) {
        Some(pos) if step > 0 => (pos + 1) % len,
        Some(pos) => (pos + len - 1) % len,
        None if step > 0 => 0,
        None => len - 1,
    };
    Some(ordered[idx].0)
}

/// Where the scene camera stood on the last frame drawn. The game reads it
/// for a view mod's projections and world picks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewCamera {
    /// The camera's place in game space, in metres.
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    /// The camera's pitch in degrees. Positive pitch looks down.
    pub pitch_deg: f32,
    /// The vertical field of view, in degrees.
    pub fov_deg: f32,
    /// The window's size in logical pixels.
    pub viewport: [f32; 2],
}

impl ViewCamera {
    /// The camera's directions and how wide it sees (`Basis`).
    fn basis(&self) -> Option<Basis> {
        let [width, height] = self.viewport;
        let finite = (self.pos.iter())
            .chain(&[self.yaw_deg, self.pitch_deg, self.fov_deg, width, height])
            .all(|n| n.is_finite());
        if !finite || width < 1.0 || height < 1.0 {
            return None;
        }
        let (forward, right, up) = sim::math::angle_vectors([self.pitch_deg, self.yaw_deg, 0.0]);
        let (sin, cos) = collision::trig::sin_cos_deg(self.fov_deg.clamp(1.0, 170.0) / 2.0);
        let tan = sin / cos;
        Some(Basis {
            forward,
            right,
            up,
            half: [tan * width / height, tan],
        })
    }

    /// Where `point` (game space, metres) shows on the window. A point
    /// behind the camera has no window position, and its flags say so.
    pub fn project(&self, point: [f32; 3]) -> Option<ViewScreenPoint> {
        let Basis {
            forward,
            right,
            up,
            half,
        } = self.basis()?;
        if !point.iter().all(|n| n.is_finite()) {
            return None;
        }
        let delta: [f32; 3] = std::array::from_fn(|i| point[i] - self.pos[i]);
        let depth = sim::math::dot(delta, forward);
        if depth <= 0.01 {
            return Some(ViewScreenPoint {
                depth,
                ..ViewScreenPoint::default()
            });
        }
        let ndc_x = sim::math::dot(delta, right) / (depth * half[0]);
        let ndc_y = sim::math::dot(delta, up) / (depth * half[1]);
        let nx = (ndc_x + 1.0) / 2.0;
        let ny = (1.0 - ndc_y) / 2.0;
        let mut flags = screen_flags::IN_FRONT;
        if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny) {
            flags |= screen_flags::ON_SCREEN;
        }
        Some(ViewScreenPoint {
            x: nx * self.viewport[0],
            y: ny * self.viewport[1],
            nx,
            ny,
            depth,
            flags,
        })
    }

    /// The ray from the camera through the window position `cursor`
    /// (logical pixels): where it starts and its direction, both in game
    /// space.
    pub fn ray(&self, cursor: [f32; 2]) -> Option<([f32; 3], [f32; 3])> {
        let Basis {
            forward,
            right,
            up,
            half,
        } = self.basis()?;
        if !cursor.iter().all(|n| n.is_finite()) {
            return None;
        }
        let ndc_x = cursor[0] / self.viewport[0] * 2.0 - 1.0;
        let ndc_y = 1.0 - cursor[1] / self.viewport[1] * 2.0;
        let mut dir: [f32; 3] = std::array::from_fn(|i| {
            forward[i] + right[i] * ndc_x * half[0] + up[i] * ndc_y * half[1]
        });
        (sim::math::normalize(&mut dir) > 0.0).then_some((self.pos, dir))
    }
}

/// A camera's forward, right and up directions in game space, and how far
/// the window's right edge (`half[0]`) and top edge (`half[1]`) stand from
/// its middle at one metre in front of the camera.
struct Basis {
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    half: [f32; 2],
}

/// An object a world pick can hit: a character, a door, a placeable or a
/// trigger. The pick treats it as an upright cylinder standing on its feet.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PickTarget {
    /// The object's view entity ID.
    pub entity_id: u32,
    /// What the privacy filter reads about the object.
    pub candidate: PickCandidate,
    /// A `mod_abi::view::pick_object_kind` value.
    pub object_kind: u32,
    /// `mod_abi::view::pick_flags` bits.
    pub flags: u32,
    /// Where the object stands, in game-space metres.
    pub feet_m: [f32; 3],
    pub radius_m: f32,
    pub height_m: f32,
}

/// Where a pick's ray met the level's floor or walls.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GroundHit {
    pub distance_m: f32,
    pub pos: [f32; 3],
    /// The surface is flat enough for a character to walk on.
    pub walkable: bool,
}

/// How far along the ray (`origin`, unit `dir`) it enters the upright
/// cylinder of `target`, if it does.
fn cylinder_hit(origin: [f32; 3], dir: [f32; 3], target: &PickTarget) -> Option<f32> {
    let [cx, cy, bottom] = target.feet_m;
    let top = bottom + target.height_m.max(0.0);
    let radius = target.radius_m.max(0.0);
    let (ox, oy) = (origin[0] - cx, origin[1] - cy);
    let a = dir[0] * dir[0] + dir[1] * dir[1];
    let c = ox * ox + oy * oy - radius * radius;
    let (mut enter, mut exit) = if a < 1e-8 {
        if c > 0.0 {
            return None;
        }
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        let b = 2.0 * (ox * dir[0] + oy * dir[1]);
        let disc = b * b - 4.0 * a * c;
        if disc < 0.0 {
            return None;
        }
        let root = disc.sqrt();
        ((-b - root) / (2.0 * a), (-b + root) / (2.0 * a))
    };
    if dir[2].abs() < 1e-8 {
        if !(bottom..=top).contains(&origin[2]) {
            return None;
        }
    } else {
        let low = (bottom - origin[2]) / dir[2];
        let high = (top - origin[2]) / dir[2];
        enter = enter.max(low.min(high));
        exit = exit.min(low.max(high));
    }
    (enter <= exit && exit >= 0.0).then_some(enter.max(0.0))
}

/// The nearest thing the ray (`origin`, unit `dir`) meets within `max_m`
/// metres: an object from `targets` that `view_pick_visible` lets a view
/// mod see, or the level at `ground`. Objects the filter hides are skipped,
/// so the pick goes on to whatever lies behind them.
pub fn pick_world(
    (origin, dir): ([f32; 3], [f32; 3]),
    max_m: f32,
    targets: &[PickTarget],
    ground: Option<GroundHit>,
) -> WorldPickResult {
    let mut best = WorldPickResult {
        hit_kind: pick_kind::NONE,
        entity_id: NO_ID,
        ..WorldPickResult::default()
    };
    let mut best_distance = max_m;
    if let Some(ground) = ground.filter(|hit| hit.distance_m <= max_m) {
        best_distance = ground.distance_m;
        best = WorldPickResult {
            hit_kind: pick_kind::GROUND,
            entity_id: NO_ID,
            object_kind: pick_object_kind::NONE,
            flags: 0,
            world_pos: ground.pos,
            menu_pos: ground.pos,
            distance_m: ground.distance_m,
            walkable: u32::from(ground.walkable),
        };
    }
    for target in targets.iter().filter(|t| view_pick_visible(t.candidate)) {
        let Some(distance) = cylinder_hit(origin, dir, target) else {
            continue;
        };
        if distance > best_distance {
            continue;
        }
        best_distance = distance;
        let [x, y, z] = target.feet_m;
        best = WorldPickResult {
            hit_kind: target.candidate.kind,
            entity_id: target.entity_id,
            object_kind: target.object_kind,
            flags: target.flags,
            world_pos: std::array::from_fn(|i| origin[i] + dir[i] * distance),
            menu_pos: [x, y, z + target.height_m + 0.25],
            distance_m: distance,
            walkable: 0,
        };
    }
    best
}
