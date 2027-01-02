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
pub const MIN_DISTANCE_M: f32 = 1.2;
/// The farthest the rig stands from the character, in metres.
pub const MAX_DISTANCE_M: f32 = MAX_CAMERA_RIG_RADIUS_M;
/// Where the rig starts, in metres from the character (`camerastyle.2da` row 0 `DEFAULT`).
pub const START_DISTANCE_M: f32 = 3.2;
/// How far one notch of the mouse wheel zooms, in metres.
pub const ZOOM_STEP_M: f32 = 0.5;
/// How fast Q and E (or A and D) turn the rig by default, in degrees per second
/// (`camerastyle.2da` row 0 `DEFAULT` `rotation`).
pub const PAN_DEG_PER_SEC: f32 = 180.0;
/// How far the rig orbits for each pixel the mouse moves while the right
/// button is held, in degrees.
pub const ORBIT_DEG_PER_PIXEL: f32 = 0.25;
/// The rig's pitch range in degrees. Positive pitch looks down.
pub const MIN_PITCH_DEG: f32 = -15.0;
pub const MAX_PITCH_DEG: f32 = 60.0;
/// The pitch the rig starts at, looking gently down (`90° - 83°` from `camerastyle.2da` row 0).
pub const START_PITCH_DEG: f32 = 7.0;
/// Vertical camera offset above the character's head (`camerastyle.2da` row 0 `height`), metres.
pub const START_HEIGHT_M: f32 = 0.45;
/// Vertical field of view (`camerastyle.2da` row 0 `viewangle`), degrees.
pub const START_FOV_DEG: f32 = 55.0;
/// How quickly the rig catches up with where it should be, per second. At
/// 10 per second it covers about 63% of the gap in a tenth of a second.
pub const FOLLOW_RATE: f32 = 10.0;
/// Default character head / `camerahook` height above soles, in metres.
pub const FOCUS_HEIGHT_M: f32 = 1.63;
/// How far to the side the over-the-shoulder view looks from, in metres.
pub const SHOULDER_M: f32 = 0.6;
/// How quickly the rig turns back behind a moving character, per second,
/// while the player does not orbit it.
pub const BEHIND_RATE: f32 = 2.0;
/// Seconds of movement without vertical camera orbit before a manual pitch
/// gently drifts back toward the area's default pitch. While standing still,
/// manual pitch stays put so the player can inspect their character freely.
pub const PITCH_RELAX_DELAY_SECS: f32 = 2.0;
/// Rate per second at which manual pitch drifts back to the default pitch
/// while moving after `PITCH_RELAX_DELAY_SECS`.
pub const PITCH_RELAX_RATE: f32 = 2.5;

/// One row of `camerastyle.2da` (`DEFAULT`, `EbonHawk`, `OutDoor`, `Combat`, ...).
///
/// In KOTOR's table, `pitch` is measured up from straight down (90° = level
/// horizon, 83° = 7° downward). Here `pitch_deg` stores the downward pitch
/// (`90.0 - raw_pitch`) in the sim's convention where positive pitch looks down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraStyle {
    /// Horizontal distance behind the character (`distance`), in metres.
    pub distance_m: f32,
    /// Downward pitch (`90° - pitch`), in degrees. Positive looks down.
    pub pitch_deg: f32,
    /// Camera height offset above the character's head (`height`), in metres.
    pub height_m: f32,
    /// Vertical field of view (`viewangle`), in degrees.
    pub fov_deg: f32,
    /// Camera yaw rotation speed (`rotation`), in degrees per second.
    pub rotation_deg_per_sec: f32,
    /// Camera follow speed (`speed`).
    pub speed: f32,
}

impl CameraStyle {
    /// Row 0 (`DEFAULT` — indoor areas such as Endar Spire & Peragus).
    pub const fn kotor_default() -> Self {
        Self {
            distance_m: START_DISTANCE_M,
            pitch_deg: START_PITCH_DEG,
            height_m: START_HEIGHT_M,
            fov_deg: START_FOV_DEG,
            rotation_deg_per_sec: PAN_DEG_PER_SEC,
            speed: 20.0,
        }
    }

    /// Row 8 (`Combat` — combat camera framing).
    pub const fn kotor_combat() -> Self {
        Self {
            distance_m: 3.6,
            pitch_deg: 14.0,
            height_m: 0.55,
            fov_deg: 55.0,
            rotation_deg_per_sec: 90.0,
            speed: 20.0,
        }
    }

    /// The style that is `part` of the way from this one to `to`, from 0 to 1.
    pub fn toward(self, to: Self, part: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * part;
        Self {
            distance_m: mix(self.distance_m, to.distance_m),
            pitch_deg: mix(self.pitch_deg, to.pitch_deg),
            height_m: mix(self.height_m, to.height_m),
            fov_deg: mix(self.fov_deg, to.fov_deg),
            rotation_deg_per_sec: mix(self.rotation_deg_per_sec, to.rotation_deg_per_sec),
            speed: mix(self.speed, to.speed),
        }
    }

    /// Parses one row of `camerastyle.2da`, clamping to safe bounds.
    pub fn from_twoda(table: &fmt_odyssey::twoda::TwoDa, row: usize) -> Option<Self> {
        if row >= table.cells.len() {
            return None;
        }
        let fallback = Self::kotor_default();
        let distance_m = table
            .float(row, "distance")
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(fallback.distance_m)
            .clamp(MIN_DISTANCE_M, MAX_DISTANCE_M);
        let pitch_deg = table
            .float(row, "pitch")
            .filter(|v| v.is_finite())
            .map_or(fallback.pitch_deg, |raw| 90.0 - raw)
            .clamp(MIN_PITCH_DEG, MAX_PITCH_DEG);
        let height_m = table
            .float(row, "height")
            .filter(|v| v.is_finite())
            .unwrap_or(fallback.height_m)
            .clamp(-0.5, 6.0);
        let fov_deg = table
            .float(row, "viewangle")
            .filter(|v| v.is_finite() && *v >= 20.0)
            .unwrap_or(fallback.fov_deg)
            .clamp(20.0, 110.0);
        let rotation_deg_per_sec = table
            .float(row, "rotation")
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(fallback.rotation_deg_per_sec)
            .clamp(30.0, 360.0);
        let speed = table
            .float(row, "speed")
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(fallback.speed);
        Some(Self {
            distance_m,
            pitch_deg,
            height_m,
            fov_deg,
            rotation_deg_per_sec,
            speed,
        })
    }
}

impl Default for CameraStyle {
    fn default() -> Self {
        Self::kotor_default()
    }
}

/// Exploration and combat camera styles resolved for an area from `.are`'s
/// `CameraStyle` and `camerastyle.2da`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaCameraStyles {
    pub exploration: CameraStyle,
    pub combat: CameraStyle,
}

impl Default for AreaCameraStyles {
    fn default() -> Self {
        Self {
            exploration: CameraStyle::kotor_default(),
            combat: CameraStyle::kotor_combat(),
        }
    }
}

impl AreaCameraStyles {
    /// Resolves the area's exploration `CameraStyle` row (falling back to row 0
    /// `DEFAULT`) and the `"Combat"` row (by label, falling back to row 8) from
    /// `camerastyle.2da`.
    pub fn from_twoda(table: Option<&fmt_odyssey::twoda::TwoDa>, area_style: usize) -> Self {
        let Some(table) = table else {
            return Self::default();
        };
        let exploration = CameraStyle::from_twoda(table, area_style)
            .or_else(|| CameraStyle::from_twoda(table, 0))
            .unwrap_or_else(CameraStyle::kotor_default);
        let combat_row = table.find("name", "combat").unwrap_or(8);
        let combat = CameraStyle::from_twoda(table, combat_row).unwrap_or(exploration);
        Self {
            exploration,
            combat,
        }
    }
}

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
    /// Direct angular orbit delta this frame, in degrees (`[yaw_right, pitch_down]`),
    /// supplied by a gamepad right stick.
    pub orbit_deg: [f32; 2],
    /// The controlled character's facing, in degrees.
    pub leader_yaw: f32,
    /// The controlled character moves this frame.
    pub leader_moving: bool,
    /// Gently recenter the camera behind the leader while moving forward
    /// (Classic KOTOR chase-cam; disabled in Modern WASD+RMB so strafing
    /// and backing up never spin the camera).
    pub auto_follow: bool,
    /// Character head/`camerahook` height above soles (metres); `<= 0.0` falls
    /// back to `FOCUS_HEIGHT_M` (1.63 m).
    pub head_height_m: f32,
}

/// The camera rig (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraRig {
    pub view: RigView,
    /// Active `camerastyle.2da` parameters for the current area/state.
    pub style: CameraStyle,
    /// The rig's turn around the character, in degrees.
    pub yaw_deg: f32,
    /// The rig's pitch, in degrees. Positive looks down.
    pub pitch_deg: f32,
    /// How far horizontally the rig stands behind the character, in metres.
    pub distance_m: f32,
    /// How far the rig is zooming to, in metres.
    pub target_distance_m: f32,
    /// Current smoothed vertical offset above the character's head, in metres.
    pub height_m: f32,
    /// Current smoothed vertical field of view, in degrees.
    pub fov_deg: f32,
    /// Where the rig pivots (character head in game space, metres), once it
    /// has followed the character for a frame.
    pub focus_m: Option<[f32; 3]>,
    /// Player manually zoomed with mouse wheel since the last area load.
    manual_zoom: bool,
    /// Player manually pitched with RMB or right-stick orbit since the last area load.
    manual_pitch: bool,
    /// Moving time elapsed since the last manual vertical pitch input.
    pitch_idle_secs: f32,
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
    let x = sim::math::fmax(rate * dt, 0.0);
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
    /// A rig behind a character that faces `leader_yaw` degrees, using the
    /// default indoor KOTOR camera style (`camerastyle.2da` row 0).
    pub fn new(leader_yaw: f32) -> Self {
        Self::with_style(leader_yaw, CameraStyle::kotor_default())
    }

    /// A rig behind a character facing `leader_yaw` degrees with `style`.
    pub fn with_style(leader_yaw: f32, style: CameraStyle) -> Self {
        Self {
            view: RigView::default(),
            style,
            yaw_deg: leader_yaw,
            pitch_deg: style.pitch_deg,
            distance_m: style.distance_m,
            target_distance_m: style.distance_m,
            height_m: style.height_m,
            fov_deg: style.fov_deg,
            focus_m: None,
            manual_zoom: false,
            manual_pitch: false,
            pitch_idle_secs: 0.0,
        }
    }

    /// Updates the rig's active `CameraStyle`. When `snap` is true (e.g. a new
    /// area loaded), resets distance, height, pitch, FOV, and manual overrides
    /// immediately; otherwise smoothly transitions to the new style.
    pub fn set_style(&mut self, style: CameraStyle, snap: bool) {
        let changed = (self.style.distance_m - style.distance_m).abs() > 1e-3
            || (self.style.pitch_deg - style.pitch_deg).abs() > 1e-3;
        self.style = style;
        if snap {
            self.distance_m = style.distance_m;
            self.target_distance_m = style.distance_m;
            self.pitch_deg = style.pitch_deg;
            self.height_m = style.height_m;
            self.fov_deg = style.fov_deg;
            self.manual_zoom = false;
            self.manual_pitch = false;
            self.pitch_idle_secs = 0.0;
        } else if changed || !self.manual_zoom {
            self.target_distance_m = style.distance_m;
            if changed {
                self.manual_zoom = false;
            }
        }
    }

    /// Changes the style by a little, on the way to that of another area. The distance and the pitch
    /// that the player chose stay.
    pub fn blend_style(&mut self, style: CameraStyle) {
        self.style = style;
        if !self.manual_zoom {
            self.target_distance_m = style.distance_m;
        }
    }

    /// Updates the rig's horizontal yaw to match an external camera view (for
    /// instance, when returning to third person from first person).
    pub fn sync_yaw(&mut self, yaw_deg: f32) {
        if yaw_deg.is_finite() {
            self.yaw_deg = yaw_deg.rem_euclid(360.0);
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
        if input.wheel.is_finite() && input.wheel != 0.0 {
            self.target_distance_m = (self.target_distance_m - input.wheel * ZOOM_STEP_M)
                .clamp(MIN_DISTANCE_M, MAX_DISTANCE_M);
            self.manual_zoom = true;
        }
        let mouse_orbit = input.orbit != [0.0; 2] && input.orbit.iter().all(|n| n.is_finite());
        let pad_orbit =
            input.orbit_deg != [0.0; 2] && input.orbit_deg.iter().all(|n| n.is_finite());
        let orbiting = mouse_orbit || pad_orbit;
        if input.pan.is_finite() {
            let pan_rate = self.style.rotation_deg_per_sec;
            self.yaw_deg -= input.pan.clamp(-1.0, 1.0) * pan_rate * dt;
        }
        if orbiting {
            if mouse_orbit {
                self.yaw_deg -= input.orbit[0] * ORBIT_DEG_PER_PIXEL;
                self.pitch_deg = (self.pitch_deg + input.orbit[1] * ORBIT_DEG_PER_PIXEL)
                    .clamp(MIN_PITCH_DEG, MAX_PITCH_DEG);
            }
            if pad_orbit {
                self.yaw_deg -= input.orbit_deg[0];
                self.pitch_deg =
                    (self.pitch_deg + input.orbit_deg[1]).clamp(MIN_PITCH_DEG, MAX_PITCH_DEG);
            }
            if (mouse_orbit && input.orbit[1].abs() > 0.0)
                || (pad_orbit && input.orbit_deg[1].abs() > 0.0)
            {
                self.manual_pitch = true;
                self.pitch_idle_secs = 0.0;
            }
        } else {
            if self.manual_pitch {
                if input.leader_moving {
                    self.pitch_idle_secs += dt;
                    if self.pitch_idle_secs >= PITCH_RELAX_DELAY_SECS {
                        self.pitch_deg =
                            approach(self.pitch_deg, self.style.pitch_deg, PITCH_RELAX_RATE, dt);
                        if (self.pitch_deg - self.style.pitch_deg).abs() < 0.1 {
                            self.pitch_deg = self.style.pitch_deg;
                            self.manual_pitch = false;
                            self.pitch_idle_secs = 0.0;
                        }
                    }
                } else {
                    // Standing still: keep the player's chosen pitch for character inspection.
                    self.pitch_idle_secs = 0.0;
                }
            } else {
                self.pitch_deg = approach(self.pitch_deg, self.style.pitch_deg, FOLLOW_RATE, dt);
            }
            if self.view == RigView::BehindLeader
                && input.auto_follow
                && input.leader_moving
                && input.pan == 0.0
                && input.leader_yaw.is_finite()
            {
                let gap = turn(input.leader_yaw, self.yaw_deg);
                self.yaw_deg += gap * follow_part(BEHIND_RATE, dt);
            }
        }
        self.yaw_deg = self.yaw_deg.rem_euclid(360.0);
        self.distance_m = approach(self.distance_m, self.target_distance_m, FOLLOW_RATE, dt);
        self.height_m = approach(self.height_m, self.style.height_m, FOLLOW_RATE, dt);
        self.fov_deg = approach(self.fov_deg, self.style.fov_deg, FOLLOW_RATE, dt);
        let head_h = if input.head_height_m.is_finite() && input.head_height_m > 0.0 {
            input.head_height_m
        } else {
            FOCUS_HEIGHT_M
        };
        let wanted = [feet_m[0], feet_m[1], feet_m[2] + head_h];
        self.focus_m = Some(match self.focus_m {
            Some(focus) => std::array::from_fn(|i| approach(focus[i], wanted[i], FOLLOW_RATE, dt)),
            None => wanted,
        });
    }

    /// The rig's shot: where the camera stands, its angles, and FOV.
    /// `wall_trace` stops the camera at the first wall or ceiling between
    /// the character's head pivot and the desired camera position.
    pub fn shot(
        &self,
        fallback_fov: f32,
        wall_trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
    ) -> Option<CameraShot> {
        let focus = self.focus_m?;
        let angles = [self.pitch_deg, self.yaw_deg, 0.0];
        let (sin_y, cos_y) = sim::math::sin_cos_deg(self.yaw_deg);
        let side = match self.view {
            RigView::BehindLeader => 0.0,
            RigView::OverShoulder => SHOULDER_M,
        };
        let pivot = [focus[0] + sin_y * side, focus[1] - cos_y * side, focus[2]];
        let zoom_scale =
            (self.distance_m / sim::math::fmax(self.style.distance_m, 0.5)).clamp(0.4, 3.0);
        let base_dist = self.distance_m;
        let base_height = self.height_m * zoom_scale;
        let delta_pitch = self.pitch_deg - self.style.pitch_deg;
        let (sp, cp) = sim::math::sin_cos_deg(delta_pitch);
        let dist_h = sim::math::fmax(base_dist * cp - base_height * sp, 0.4);
        let height_v = base_dist * sp + base_height * cp;
        let wanted = [
            pivot[0] - cos_y * dist_h,
            pivot[1] - sin_y * dist_h,
            pivot[2] + height_v,
        ];
        let fov = if self.fov_deg.is_finite() && self.fov_deg >= 20.0 {
            self.fov_deg
        } else {
            fallback_fov
        };
        Some((wall_trace(pivot, wanted), angles, fov))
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
    /// Original KOTOR PC layout (default): `W`/`S` forward/back, `A`/`D`
    /// camera pan, `Z`/`C` strafe left/right, `Q`/`E` cycle hostile targets,
    /// `LMB+RMB` forward, `RMB` drag orbit, scroll wheel zoom.
    #[default]
    Classic,
    /// Modern hybrid layout: `W`/`A`/`S`/`D` move & strafe relative to camera,
    /// `RMB` drag orbits camera, scroll wheel zooms.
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

/// Cycles through visible targets in `near` for the Classic mode's next and
/// previous target keys (`Q` / `E`, rule S3).
///
/// - In combat (`in_combat == true`), steps only through hostile creatures in
///   sight.
/// - Outside combat (`in_combat == false`), steps through every selectable
///   object in `near` that is in sight (hostile creatures, hostile placeables,
///   doors, containers, friendly characters, and detected mines).
pub fn cycle_classic_targets(
    near: &[Selectable],
    in_combat: bool,
    current: Option<u32>,
    step: i8,
    visible: impl Fn(u32) -> bool,
) -> Option<u32> {
    let candidates: Vec<(u32, f32)> = near
        .iter()
        .filter(|n| (!in_combat || (n.hostile && n.creature)) && visible(n.id))
        .map(|n| (n.id, n.away_m))
        .collect();
    cycle_hostile_target(&candidates, current, step)
}

/// How far over a creature's soles the original games put the point that
/// the target block floats over, in metres.
pub const MENU_LIFT_M: f32 = rules::targeting::classic::MENU_LIFT;
/// The same height for the creatures whose tags are in `TALL_TAGS`.
pub const TALL_LIFT_M: f32 = rules::targeting::classic::TALL_LIFT;
/// The tags of the creatures whose menu point stands higher: Zaalbar and
/// HK-47.
pub const TALL_TAGS: [&str; 2] = ["zaalbar", "hk47"];

/// Where `entity`'s soles stand, in game-space metres. A character that
/// moves by the player's rules has its position in the middle of its
/// movement box, 24 units (0.61 metres) above its soles. Any other object's
/// position is where it stands.
pub fn soles_of(entity: &sim::EntityState) -> [f32; 3] {
    soles_at(entity, entity.position)
}

/// Where the soles of `entity` stand when its position is `[x, y, z]`, such
/// as a position blended between two snapshots for drawing.
pub fn soles_at(entity: &sim::EntityState, [x, y, z]: [f32; 3]) -> [f32; 3] {
    match entity.player {
        Some(_) => [x, y, z + sim::motion::SOLE_Z * collision::UNIT],
        None => [x, y, z],
    }
}

/// The point a creature's target block floats over, in game-space metres.
/// It stands `MENU_LIFT_M` over the creature's soles, or `TALL_LIFT_M` for
/// a creature whose tag is in `TALL_TAGS`.
pub fn creature_menu_point(entity: &sim::EntityState, tag: &str) -> [f32; 3] {
    let tall = TALL_TAGS.iter().any(|tall| tag.eq_ignore_ascii_case(tall));
    let lift = if tall { TALL_LIFT_M } else { MENU_LIFT_M };
    let [x, y, z] = soles_of(entity);
    [x, y, z + lift]
}

/// Outer distance of the Classic passive selection scan, in metres.
pub const SELECT_KEEP_M: f32 = rules::targeting::classic::KEEP_M;
/// How far a hostile creature or hostile placeable may stand from the
/// character in both games, in metres.
pub const SELECT_KEEP_HOSTILE_M: f32 = rules::targeting::classic::KEEP_HOSTILE_M;
/// How far any non-hostile object (door, container, friendly or neutral
/// character, non-hostile placeable, or detected mine) may stand in KOTOR 1,
/// in metres.
pub const SELECT_KEEP_OTHER_M: f32 = rules::targeting::classic::KEEP_OTHER_M;
/// How far any non-hostile object may stand in KOTOR 2, in metres.
pub const SELECT_KEEP_OTHER_M_TSL: f32 = rules::targeting::classic::KEEP_OTHER_M_TSL;
/// In KOTOR 2, how long sustained direct movement out of combat must last
/// before the current selection is cleared, in milliseconds.
pub const SELECT_MOVE_CLEAR_MS_TSL: u64 = rules::targeting::classic::MOVE_CLEAR_MS_TSL;
/// In KOTOR 2, the minimum direct movement speed out of combat that runs the
/// selection-clear timer, in metres per second.
pub const SELECT_MOVE_CLEAR_SPEED_TSL: f32 = rules::targeting::classic::MOVE_CLEAR_SPEED_TSL;

/// Selection and hover range in metres for one object in the Classic mode
/// (rules S1 and S2).
///
/// `marked` is true for a hostile creature or a placeable that
/// `sim::target::hostile_placeable` reports as hostile, and false for a door,
/// container, non-hostile placeable, friendly or neutral character, or mine.
pub fn selection_range_m(tsl: bool, marked: bool) -> f32 {
    if marked {
        SELECT_KEEP_HOSTILE_M
    } else if tsl {
        SELECT_KEEP_OTHER_M_TSL
    } else {
        SELECT_KEEP_OTHER_M
    }
}

/// Whether an object at `away_m` metres (full 3D distance for passive
/// selection, cursor fallback, and Q/E; ground distance for hover) lies
/// strictly within its Classic selection range. An object exactly at the
/// range boundary is excluded.
pub fn in_selection_range(tsl: bool, marked: bool, away_m: f32) -> bool {
    away_m.is_finite() && away_m < selection_range_m(tsl, marked)
}

/// Horizontal distance across the ground between two game-space points, in
/// metres (rule S2 hover range).
pub fn ground_distance_m(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    (dx * dx + dy * dy).sqrt()
}
/// How long a selected object stays selected after it goes out of sight.
pub const SELECT_SIGHT_GRACE_MS: u64 = rules::targeting::classic::SIGHT_GRACE_MS;
/// How long a selected enemy stays selected after it dies in combat.
pub const SELECT_DEAD_HOLD_MS: u64 = rules::targeting::classic::DEAD_HOLD_MS;
/// How long the party must see no enemy before a new enemy in sight is
/// selected at once.
pub const SELECT_SIGHTED_QUIET_MS: u64 = rules::targeting::classic::SIGHTED_QUIET_MS;
/// The cosine of the widest angle at which the game selects an object by
/// itself, measured from a point behind the character.
pub const SELECT_CONE_COSINE: f32 = rules::targeting::classic::CONE_COSINE;
/// How far behind the character that point stands, in metres.
pub const SELECT_CONE_BEHIND_M: f32 = rules::targeting::classic::CONE_BEHIND_M;

/// Whether an object at `at` stands in the cone in which the game selects
/// an object by itself. The character's feet are at `feet`, and `facing` is
/// the character's facing across the ground as a unit vector. The object
/// must stand in front of the character. The angle between the facing and
/// the line to the object is measured from a point `SELECT_CONE_BEHIND_M`
/// behind the character, and its cosine must be above
/// `SELECT_CONE_COSINE`.
pub fn in_selection_cone(feet: [f32; 3], facing: [f32; 2], at: [f32; 3]) -> bool {
    let ahead = [facing[0], facing[1], 0.0];
    if sim::math::dot(sim::math::sub(at, feet), ahead) < 0.0 {
        return false;
    }
    let behind = [
        feet[0] - facing[0] * SELECT_CONE_BEHIND_M,
        feet[1] - facing[1] * SELECT_CONE_BEHIND_M,
        feet[2],
    ];
    let mut line = sim::math::sub(at, behind);
    sim::math::normalize(&mut line) > 0.0 && sim::math::dot(line, ahead) > SELECT_CONE_COSINE
}

/// The angle of `at` from the facing of a character at `feet`, in degrees
/// from 0 up to 360, counted counter-clockwise. The game orders its list of
/// near objects by this angle.
pub fn selection_angle(feet: [f32; 3], facing: [f32; 2], at: [f32; 3]) -> f32 {
    let to = collision::trig::atan2_deg(at[1] - feet[1], at[0] - feet[0]);
    let from = collision::trig::atan2_deg(facing[1], facing[0]);
    (to - from).rem_euclid(360.0)
}

/// One object within the selection range, as `classic_select` reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selectable {
    /// The object's entity ID.
    pub id: u32,
    /// The object's angle from the character's facing (`selection_angle`).
    pub angle_deg: f32,
    /// How far the object stands from the character's feet, in metres.
    pub away_m: f32,
    /// The object stands in the cone in front of the character
    /// (`in_selection_cone`).
    pub in_cone: bool,
    /// The object is hostile to the party.
    pub hostile: bool,
    /// The object is a creature.
    pub creature: bool,
    /// The object is a detected hostile mine.
    pub mine: bool,
}

/// What the Classic selection remembers from one frame to the next. The
/// times are in milliseconds of the sim's clock, so no time passes while
/// the game is paused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionMemory {
    /// The object the two timers below belong to.
    of: Option<u32>,
    /// When the selected object went out of sight.
    lost_since: Option<u64>,
    /// When the selected enemy was first found dead or out of action.
    down_since: Option<u64>,
    /// When the party last saw a hostile creature.
    creature_seen: Option<u64>,
    /// When the party last saw a detected hostile mine.
    mine_seen: Option<u64>,
    /// In KOTOR 2, when sustained direct movement out of combat began.
    moving_since: Option<u64>,
}

impl SelectionMemory {
    /// KOTOR 2's selection clear while the player moves directly out of
    /// combat (rule S4).
    ///
    /// When `tsl` is true, `!in_combat`, `current` is `Some(_)`, and
    /// `speed_m_s` stays at or above `SELECT_MOVE_CLEAR_SPEED_TSL` for
    /// `SELECT_MOVE_CLEAR_MS_TSL`, returns `None` and resets the timer so
    /// passive selection picks again from the front cone. In KOTOR 1, in
    /// combat, or below the speed threshold, resets the timer and keeps
    /// `current`.
    pub fn clear_on_move(
        &mut self,
        tsl: bool,
        in_combat: bool,
        speed_m_s: f32,
        now_ms: u64,
        current: Option<u32>,
    ) -> Option<u32> {
        if !tsl
            || in_combat
            || current.is_none()
            || !speed_m_s.is_finite()
            || speed_m_s < SELECT_MOVE_CLEAR_SPEED_TSL
        {
            self.moving_since = None;
            return current;
        }
        if self.of.is_some() && self.of != current {
            self.moving_since = None;
        }
        let since = *self.moving_since.get_or_insert(now_ms);
        if now_ms.saturating_sub(since) >= SELECT_MOVE_CLEAR_MS_TSL {
            self.moving_since = None;
            return None;
        }
        current
    }

    /// Resets the KOTOR 2 movement selection-clear timer (e.g. after a click).
    pub fn reset_move_clear(&mut self) {
        self.moving_since = None;
    }
}

/// What a left click in the world does in the Classic mode, as KOTOR's
/// click does. `current` is the selected object and `hovered` the object
/// under the cursor, by entity ID. Returns the selected object after the
/// click, and whether the click performs the selected object's default
/// action.
///
/// - A click on the selected object performs its default action.
/// - A click on any other object only selects it.
/// - A click on empty ground keeps the selection. It clears the selection
///   only when `clear_on_ground` is true, which is the player's Clear
///   Target on Ground Click option.
pub fn classic_click(
    current: Option<u32>,
    hovered: Option<u32>,
    clear_on_ground: bool,
) -> (Option<u32>, bool) {
    match hovered {
        Some(id) if Some(id) == current => (current, true),
        Some(id) => (Some(id), false),
        None if clear_on_ground => (None, false),
        None => (current, false),
    }
}

/// One frame of the Classic selection (`classic_select`).
#[derive(Debug, Clone, Copy)]
pub struct SelectionFrame<'a> {
    /// Every object within `SELECT_KEEP_M` of the character that the
    /// player may select. Dead creatures and open doors are not in it.
    pub near: &'a [Selectable],
    /// The selected object's entity ID, after this frame's click.
    pub current: Option<u32>,
    /// The selected object is a creature that is dead or out of action.
    pub current_down: bool,
    /// The party is in combat.
    pub in_combat: bool,
    pub now_ms: u64,
}

/// The object the Classic mode selects this frame, by the rules of
/// KOTOR's passive selection. `visible` says whether the character can see
/// an object, by its entity ID.
///
/// - The selected object stays selected while it is in `near` and in
///   sight. It also stays selected for `SELECT_SIGHT_GRACE_MS` after it
///   goes out of sight.
/// - In combat, a selected creature that dies stays selected for
///   `SELECT_DEAD_HOLD_MS` while another hostile creature is in `near`.
/// - When a hostile creature or a detected hostile mine comes into sight and
///   the party has seen none of that kind for `SELECT_SIGHTED_QUIET_MS`, that
///   object is selected. Hostile placeables are not auto-selected by sighting.
/// - When a new target is needed in combat, and a hostile creature is near,
///   the nearest hostile in sight in the cone is taken. If there is none,
///   any hostile in sight is taken. If there is none either, the nearest
///   object in the cone that is not hostile is taken.
/// - Otherwise the nearest object in sight in the cone is taken.
/// - When nothing qualifies, nothing is selected.
pub fn classic_select(
    memory: &mut SelectionMemory,
    frame: SelectionFrame<'_>,
    visible: impl Fn(u32) -> bool,
) -> Option<u32> {
    if memory.of != frame.current {
        memory.lost_since = None;
        memory.down_since = None;
    }
    let chosen = choose(memory, frame, visible);
    memory.of = chosen;
    chosen
}

/// The work of `classic_select`, before it notes what it chose.
fn choose(
    memory: &mut SelectionMemory,
    frame: SelectionFrame<'_>,
    visible: impl Fn(u32) -> bool,
) -> Option<u32> {
    let SelectionFrame {
        near,
        mut current,
        current_down,
        in_combat,
        now_ms,
    } = frame;
    let since = |at: u64| now_ms.saturating_sub(at);
    let mut cone: Vec<&Selectable> = near.iter().filter(|n| n.in_cone).collect();
    cone.sort_by(|a, b| a.away_m.total_cmp(&b.away_m));
    let mut all: Vec<&Selectable> = near.iter().collect();
    all.sort_by(|a, b| a.angle_deg.total_cmp(&b.angle_deg));
    let hostile_creature = near.iter().any(|n| n.hostile && n.creature);
    let mut found = current.is_some_and(|id| near.iter().any(|n| n.id == id));
    // A dead creature has left `near`.
    if in_combat && hostile_creature && !found && current_down {
        let down = *memory.down_since.get_or_insert(now_ms);
        found = since(down) < SELECT_DEAD_HOLD_MS;
    } else {
        memory.down_since = None;
    }
    let quiet = |seen: Option<u64>| seen.is_none_or(|at| since(at) >= SELECT_SIGHTED_QUIET_MS);
    let mut saw_creature = false;
    let mut saw_mine = false;
    let mut picked_sighted = None;
    for n in &all {
        if !n.hostile || (!n.creature && !n.mine) || !visible(n.id) {
            continue;
        }
        if n.mine {
            saw_mine = true;
            if quiet(memory.mine_seen) {
                picked_sighted = Some(n.id);
                break;
            }
        } else {
            saw_creature = true;
            if quiet(memory.creature_seen) {
                picked_sighted = Some(n.id);
                break;
            }
        }
    }
    if let Some(id) = picked_sighted {
        current = Some(id);
        found = true;
        memory.lost_since = None;
        memory.down_since = None;
    }
    if saw_creature {
        memory.creature_seen = Some(now_ms);
    }
    if saw_mine {
        memory.mine_seen = Some(now_ms);
    }
    if let (true, Some(id)) = (found, current) {
        if visible(id) {
            memory.lost_since = None;
            return Some(id);
        }
        let lost = *memory.lost_since.get_or_insert(now_ms);
        if since(lost) < SELECT_SIGHT_GRACE_MS {
            return Some(id);
        }
    }
    memory.lost_since = None;
    if in_combat && hostile_creature {
        let mut fallback = None;
        for near in &cone {
            if !near.hostile {
                fallback = fallback.or(Some(near.id));
            } else if visible(near.id) {
                return Some(near.id);
            }
        }
        return all
            .iter()
            .find(|n| n.hostile && visible(n.id))
            .map(|n| n.id)
            .or(fallback);
    }
    cone.iter().find(|n| visible(n.id)).map(|n| n.id)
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
    let top = bottom + sim::math::fmax(target.height_m, 0.0);
    let radius = sim::math::fmax(target.radius_m, 0.0);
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
        enter = sim::math::fmax(enter, sim::math::fmin(low, high));
        exit = sim::math::fmin(exit, sim::math::fmax(low, high));
    }
    (enter <= exit && enter > 0.0).then_some(enter)
}

/// The nearest thing the ray (`origin`, unit `dir`) meets within `max_m`
/// metres: an object from `targets` that `view_pick_visible` lets a view
/// mod see, or the level at `ground`. Objects the filter hides are skipped,
/// so the pick goes on to whatever lies behind them.
pub fn pick_world(
    ray: ([f32; 3], [f32; 3]),
    max_m: f32,
    targets: &[PickTarget],
    ground: Option<GroundHit>,
) -> WorldPickResult {
    pick_world_held(ray, max_m, targets, ground, None)
}

/// `pick_world`, where the object `held` stays the pick while the ray still
/// meets it in front of the level, even when another object stands nearer
/// along the ray. The game passes the object hovered on the last frame when
/// the player's Steady Hover option is on, and `None` otherwise.
pub fn pick_world_held(
    (origin, dir): ([f32; 3], [f32; 3]),
    max_m: f32,
    targets: &[PickTarget],
    ground: Option<GroundHit>,
    held: Option<u32>,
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
    let reach = best_distance;
    let mut kept = None;
    for target in targets.iter().filter(|t| view_pick_visible(t.candidate)) {
        let Some(distance) = cylinder_hit(origin, dir, target) else {
            continue;
        };
        let at = std::array::from_fn(|i| origin[i] + dir[i] * distance);
        if held == Some(target.entity_id) && distance <= reach {
            kept = Some(pick_result(target, at, distance));
        }
        if distance > best_distance {
            continue;
        }
        best_distance = distance;
        best = pick_result(target, at, distance);
    }
    kept.unwrap_or(best)
}

/// The pick of `target`, met at `at`, `distance` metres along the ray.
pub fn pick_result(target: &PickTarget, at: [f32; 3], distance: f32) -> WorldPickResult {
    let [x, y, z] = target.feet_m;
    WorldPickResult {
        hit_kind: target.candidate.kind,
        entity_id: target.entity_id,
        object_kind: target.object_kind,
        flags: target.flags,
        world_pos: at,
        menu_pos: [x, y, z + target.height_m + 0.25],
        distance_m: distance,
        walkable: 0,
    }
}

/// How far from the cursor an object's reticle point may stand on the
/// window for the cursor to take it when the cursor is over no object, as a
/// share of the window's diagonal.
pub const HEAD_REACH: f32 = rules::targeting::classic::HEAD_REACH;

/// The object whose reticle point stands nearest the cursor on the window,
/// within `HEAD_REACH` of the window's diagonal, as KOTOR's cursor takes it
/// when it is over no object. `heads` gives each object's key and its
/// point on the window, in pixels, for the objects in front of the camera.
/// `seen` says whether the character can see an object. It is asked in
/// order of nearness, so only the nearest objects are traced.
pub fn nearest_head<K: Copy>(
    cursor: [f32; 2],
    viewport: [f32; 2],
    heads: impl IntoIterator<Item = (K, [f32; 2])>,
    seen: impl Fn(K) -> bool,
) -> Option<K> {
    let reach = (viewport[0] * viewport[0] + viewport[1] * viewport[1]) * HEAD_REACH * HEAD_REACH;
    let mut near: Vec<(f32, K)> = heads
        .into_iter()
        .map(|(key, at)| {
            let dx = at[0] - cursor[0];
            let dy = at[1] - cursor[1];
            (dx * dx + dy * dy, key)
        })
        .filter(|(apart, _)| *apart <= reach)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.into_iter().map(|(_, key)| key).find(|&key| seen(key))
}
