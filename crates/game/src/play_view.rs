//! `kjk play`'s view: the characters of the presented snapshots on their
//! KOTOR bodies, moving as JA animates players (`cast`), and JA's
//! third-person camera on the player of seat 0, from the presented
//! snapshots alone (`sim_host`).
//!
//! Each frame the view catches up with the presented time in steps of at
//! most a 60 Hz frame, following every tick's snapshot in order: what each
//! character's legs and torso start in a snapshot starts in its Ghoul2
//! player at that snapshot's time, and each step its look turns
//! (`asset_ja::angles`, as JA's game turns a player's look each client
//! frame) and the camera follows. The bodies are then placed between the
//! ticks around the moment and posed.
//!
//! The third-person camera keeps an aim point a little above the watched
//! player's eye and a place backed off behind it along the view, each
//! chasing where it should be by a share of the distance every 50 ms, the
//! place the more stiffly the steeper the view and the faster it turns (with
//! the quirks; without them the place turns with the view at once and only
//! the character's movement is chased, `follow_camera`); a
//! small box traced through the level and its doors keeps both out of the
//! walls (`follow_camera`). Without the quirks the camera does not lag
//! across the view and is not pulled into the player under a low ceiling.
//!
//! A joined player's own blades (I22 C20): each prediction followed sweeps
//! them from the one before, through the others as drawn when it shows
//! (`sim::seen_cuts`, the authority's sweep); each body met once a swing
//! is a contact `combat_fx` sparks at once.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use asset_ja::angles;
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::hooks;
use asset_odyssey::model::ModelIr;
use asset_odyssey::module::Camera as PlacedCamera;
use bevy::prelude::*;
use collision::{Contents, Extents, UNIT};
use console::{CameraRequest, DumpDue, DumpFacts};
use sim::combat::damage::FriendlyFire;
use sim::module::ObjectKind;
use sim::motion;
use sim::{Instances, SimId, Snapshot};

use crate::active_scenes::CellRenderState;
use crate::anim_audit_log::{self, AuditLog};
use crate::armory::Rearms;
use crate::blade_fx::ClashShake;
use crate::camera_tune::Glide;
use crate::cast::{
    self, BodyHeads, BodyHeights, BodyRig, BodyRoots, Cast, Guns, Hitboxes, Own, Rig,
};
use crate::fight_effects::{Contact, Contacts};
use crate::first_person::{self, FirstPerson};
use crate::going_view::{Fading, Leaves};
use crate::hardware_budget::{HardwareBudget, Slice};
use crate::left_scenes::Left;
use crate::lifecycle_view::SceneCamera;
use crate::made::Made;
use crate::scene::{
    ActiveScenes, DormantCell, LiveBlades, PrimaryScene, RetiredBlades, SceneModel, SceneRoot,
    game_to_bevy,
};
use crate::script_fx::OwnScreen;
use crate::shots::{self, OwnFire, Shot};
use crate::sim_blades::{self, SimBlades};
use crate::sim_host::{OwnSeat, OwnView, PresentedSnapshot, SceneSwap};
use crate::sound::Cues;
use crate::weapon_sounds::WeaponSounds;
use crate::weapons::{Owner, Props};

/// The longest step the view takes catching up (a 60 Hz frame).
const STEP_MS: f64 = 1000.0 / 60.0;
/// JA's `cg_fov` 80 across a 4:3 screen, as a vertical field of view.
pub(crate) const FOV_DEGREES: f32 = 64.94;
const CAMERA_BOX: f32 = 4.0;
/// The steepest the camera looks down or up at its target (degrees): the
/// view's own pitch limit (`follow_camera`).
const STEEPEST: f32 = 80.0;

/// Locked on, how high the third-person camera's aim point is over the eye
/// (a share of its height): lower, so it looks down less steeply at an
/// enemy close by or off to the side over the shoulder. It eases there over
/// `LOCK_FRAMING_MS` (ms), and back as the lock goes.
const LOCK_HEIGHT: f32 = 0.6;
const LOCK_FRAMING_MS: f32 = 400.0;
/// Locked on, the camera stands further back only as far as it must for the
/// lock point to stay within this share of the screen's half height above
/// or below its middle (`lock_reach`), and at most `LOCK_RANGE_MOST` times
/// its range. It moves there, and back, by the whole of that extra range
/// over `LOCK_FRAMING_MS`. It comes back in only as far as keeps the point
/// within `LOCK_KEEP_IN` of it: between the two it stays where it is, so an
/// enemy near the edge of the share does not move it back and forth.
const LOCK_KEEP: f32 = 0.75;
const LOCK_KEEP_IN: f32 = 0.6;
const LOCK_RANGE_MOST: f32 = 1.6;
/// Under this far across (units) from its target the camera keeps its
/// heading (`ThirdPerson::last_yaw`): straight over or under it, any is
/// noise.
const LEVEL_NEAR: f32 = 1.0;
/// The camera's range, aim point and damping are the options'
/// (`camera_tune::CameraTune`, JA's by default).
const DAMP_INTERVAL_MS: f32 = 50.0;
/// How many frames the frame-time figures cover.
const FRAMES_KEPT: usize = 240;
/// How many of the own character's rewritten ticks a dump lists.
const REWRITES_KEPT: usize = 64;
/// The others a contact is looked for on: within two blades' reach and a
/// step's travel (units, the sim's `NEAR`).
const CONTACT_NEAR: f32 = 192.0;

/// Where the camera goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraMode {
    /// JA's third-person camera.
    Third,
    /// The player's own eyes (`first_person`); `Action::View` turns
    /// between it and `Third`.
    First,
    /// `distance` metres off the player along +X, 1.5 m above its soles,
    /// looking back and a little down at it (for the gait).
    Side(f32),
    /// The same, but 1.1 m above z 0 whatever the player does (for a
    /// jump's arc).
    Arc(f32),
    /// `distance` metres off the player's right, as JA's camera faces, and
    /// 1.4 m above its soles, looking back at a point 0.7 m in front of it.
    /// With `--aim` the player faces its foe, so the shot shows both
    /// fighters side by side whichever way the fight turns (for a duel).
    Flank(f32),
}

/// What the view draws with: the JA skeleton and its sequences, the play
/// body and its retargeting, and the level to keep the camera out of.
pub struct PlayViewSetup {
    /// Each seat's body's index among the scene's models.
    pub bodies: Vec<usize>,
    pub seats: u8,
    pub rig: Rig,
    /// Each seat's body lined up with JA's skeleton (the seats take them in
    /// turn); none draws JA's own model (its node `i + 1` is GLA bone `i`),
    /// for comparing with JA.
    pub body_rigs: Vec<Arc<BodyRig>>,
    /// Where to write each frame's node places (CSV), if anywhere.
    pub trace: Option<std::path::PathBuf>,
    /// The sim's level: its collision, traced with the presented doors.
    pub level: sim::Level,
    /// The camera asked for (`--camera`); none for the player's own choice:
    /// the own eyes when the settings keep them (`camera.view`), else JA's.
    pub camera: Option<CameraMode>,
    /// The players' weapons kept to their sheets.
    pub armory: crate::armory::Setup,
    /// What the creatures made in play are loaded with (`made`).
    pub made: crate::made::Setup,
    /// What the seats are dressed again with (`wardrobe`).
    pub wardrobe: crate::wardrobe::Setup,
    /// Draw the sim's blades beside the drawn ones (`sim_blades`).
    pub sim_blades: bool,
    /// Where to write each frame of the saber animation audit
    /// (`anim_audit_log`), if anywhere.
    pub audit_log: Option<std::path::PathBuf>,
    /// The game's base items' wields (`stance::Wields`).
    pub wields: crate::stance::Wields,
    /// Whether a mod of the profile sets `[presentation].anim_driver =
    /// "odyssey_native"` (`installs::presentation_odyssey_driver`).
    pub odyssey_driver: bool,
    /// Whether Jedi Academy's files loaded
    /// (`session::odyssey_anim::JaAssets::ja_available`). Without them the
    /// cast stays in `OdysseyNative` for the whole session.
    pub ja_available: bool,
}

/// Its systems; a session comes in with `install`.
pub struct PlayViewPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for PlayViewPlugin<H> {
    fn default() -> Self {
        PlayViewPlugin(std::marker::PhantomData)
    }
}

/// JA's third-person camera (units, degrees). It keeps the aim point it
/// chases and the place it chases (`location`). The camera is shown at that
/// place moved over the shoulder (`shown`), which eases toward the distance
/// the options ask for (`side`). The camera looks from the shown place along
/// the line from `location` to the aim point.
#[derive(Default, Clone, Copy)]
struct ThirdPerson {
    target: [f32; 3],
    location: [f32; 3],
    shown: [f32; 3],
    side: f32,
    /// How far the camera is from the default camera's framing into the
    /// weapon's (`armed`), and how far the weapon's framing is from the
    /// melee camera's into the guns' (`gun`), each 0 to 1 (`GLIDE_MS`); and
    /// the framing it had this frame. Camera Glide Quick moves its own pair of
    /// the two (`glide_on`, `glide_in_out`), and frames by them instead.
    armed: f32,
    gun: f32,
    glide_on: [f32; 2],
    /// Whether `glide_on` last moved into a weapon's camera, or back out.
    glide_into: bool,
    framing: crate::camera_tune::Framing,
    last_yaw: f32,
    last_pitch: f32,
    started: bool,
    /// How far above the aim point's height the place may stand this frame
    /// (units). It follows the ceiling over the camera (`ceiling_rise`).
    rise: f32,
    /// Whether a ceiling held the rise under what the framing asked for
    /// last frame.
    held: bool,
    /// What the last search for the ceiling found (`ceiling_rise`) and
    /// where it was made.
    searched: Option<CeilingSearch>,
    /// How much nearer the aim point than the framing asks the level has
    /// pulled the shown place (units), eased back out (`kept_out`).
    short: f32,
}

impl ThirdPerson {
    /// Where the camera looks: from its place at its aim point, keeping its
    /// heading when straight over or under it, and its pitch and heading when
    /// collapsed onto it.
    fn looking(&self) -> [f32; 3] {
        let along: [f32; 3] = std::array::from_fn(|i| self.target[i] - self.location[i]);
        let horiz = along[0].hypot(along[1]);
        if horiz < LEVEL_NEAR && along[2].abs() < LEVEL_NEAR {
            return [self.last_pitch, self.last_yaw, 0.0];
        }
        let mut angles = angles::look_angles(along);
        if horiz < LEVEL_NEAR {
            angles[1] = self.last_yaw;
        }
        angles
    }

    /// How far the camera is into the weapon's framing and how far that
    /// framing is toward the guns' (`armed`, `gun`), as `glide` frames by
    /// them.
    fn blends(&self, glide: Glide) -> (f32, f32) {
        match glide {
            Glide::On => (self.glide_on[0], self.glide_on[1]),
            Glide::Steady | Glide::Off => (self.armed, self.gun),
        }
    }
}

/// How long the glide into the own eyes or out of them takes (ms).
const VIEW_GLIDE_MS: f32 = 300.0;
/// How long the camera takes from where the glide in turned the view to
/// first person onto the own eyes as first person places them (ms).
const VIEW_SETTLE_MS: f32 = 70.0;
/// Within this of the eyes (metres) the camera is in the head or at the
/// back of it: the view is in first person, which keeps the head from the
/// eye and cuts the body away near it (`first_person`).
const VIEW_HEAD_CLEAR: f32 = 0.3;

/// Below this pitch, up or down (degrees), the character is not at the limit
/// the sim sets to its look.
const PITCH_FREE: f32 = 85.0;

/// Where a view glide takes the camera (`ViewGlide`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toward {
    /// Into the eyes, in third person until it reaches the head.
    Eyes,
    /// From the head onto the eyes as first person places them.
    Settle,
    /// Out of the eyes to the third-person camera, in first person until it
    /// is clear of the head.
    Out,
}

/// The camera gliding between the third-person camera and the own eyes
/// (`camera_tune::VIEW_GLIDE`). Each frame the camera stands `share` of the way (eased)
/// from where it stood as the glide began (`from`) to where it is headed
/// (`toward`). The view turns to first person or back where the camera
/// passes the back of the head (`near`, `VIEW_HEAD_CLEAR`), so the camera
/// never stands in a head that is drawn.
#[derive(Clone, Copy, Debug)]
struct ViewGlide {
    /// Where the camera stood as the glide began, taken on its first frame.
    from: Option<TalkShot>,
    share: f32,
    over_ms: f32,
    toward: Toward,
    /// The camera stood within `VIEW_HEAD_CLEAR` of the eyes last frame.
    near: bool,
    /// Where a standing body's eyes were last frame (metres): a glide out of
    /// them starts from a place that moves with the character, so one thrown
    /// back does not pass through the camera.
    eye: Option<[f32; 3]>,
    /// How far the view has turned from the heading the glide began at
    /// (degrees, past 180 once it has turned so far): the glide goes on the
    /// same way round.
    way: Option<f32>,
}

impl ViewGlide {
    fn new(toward: Toward) -> Self {
        let over_ms = match toward {
            Toward::Settle => VIEW_SETTLE_MS,
            Toward::Eyes | Toward::Out => VIEW_GLIDE_MS,
        };
        Self {
            from: None,
            share: 0.0,
            over_ms,
            toward,
            near: false,
            eye: None,
            way: None,
        }
    }

    /// Moves where a glide out of the eyes began along with the character,
    /// whose eyes are at `eye` this frame, and follows the turn of the view,
    /// which looks along `yaw`.
    fn follow(&mut self, eye: [f32; 3], yaw: f32) {
        if let Some(from) = self.from {
            let way = self.way.unwrap_or(0.0);
            self.way = Some(way + angles::wrap_180(yaw - from.1[1] - way));
        }
        let last = self.eye.replace(eye).unwrap_or(eye);
        if self.toward == Toward::Out
            && let Some(from) = self.from.as_mut()
        {
            from.0 = std::array::from_fn(|i| from.0[i] + eye[i] - last[i]);
        }
    }

    /// The shot `share` of the way from `from` to `to`: eased in and out,
    /// but the settle, which goes on at the speed the glide in had and
    /// eases out.
    fn blend(&self, from: TalkShot, to: TalkShot) -> TalkShot {
        let s = self.share.clamp(0.0, 1.0);
        let s = match self.toward {
            Toward::Settle => 1.0 - (1.0 - s) * (1.0 - s),
            Toward::Eyes | Toward::Out => s * s * (3.0 - 2.0 * s),
        };
        let place = std::array::from_fn(|i| from.0[i] + (to.0[i] - from.0[i]) * s);
        let way = [0.0, self.way.unwrap_or(0.0), 0.0];
        let angles = std::array::from_fn(|i| {
            let turn = way[i] + angles::wrap_180(to.1[i] - from.1[i] - way[i]);
            from.1[i] + turn * s
        });
        (place, angles, from.2 + (to.2 - from.2) * s)
    }
}

/// `place` on a glide into the eyes at `eye`, while the view is still in
/// third person: never nearer the eyes than `VIEW_HEAD_CLEAR`, however long
/// the frame was, so the camera never stands in a head that is drawn. It
/// waits there, on the side the glide came from (`from`), for the view to
/// turn. A glide that began nearer waits where it began.
fn short_of_head(place: [f32; 3], from: [f32; 3], eye: [f32; 3]) -> [f32; 3] {
    let (at, from, eye) = (
        Vec3::from_array(place),
        Vec3::from_array(from),
        Vec3::from_array(eye),
    );
    if at.distance(eye) >= VIEW_HEAD_CLEAR {
        return place;
    }
    let back = from - eye;
    if back.length() <= VIEW_HEAD_CLEAR {
        return from.to_array();
    }
    (eye + back.normalize() * VIEW_HEAD_CLEAR).to_array()
}

/// `place` on a glide out of the head while the view is still in first
/// person: no farther out of the head (`eyes`, as `at_head` takes them) than
/// where the view turns, however long the frame was, so the body is never
/// seen from outside without its head.
fn kept_at_head(place: [f32; 3], eyes: &[[f32; 3]]) -> [f32; 3] {
    let at = Vec3::from_array(place);
    let nearest = (eyes.iter().copied().map(Vec3::from_array))
        .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
    match nearest {
        Some(eye) if !at_head(place, eyes) => {
            (eye + (at - eye).normalize_or_zero() * (VIEW_HEAD_CLEAR + 0.002)).to_array()
        }
        _ => place,
    }
}

/// `place` on a glide to the third-person camera at `to`, once the view is in
/// third person: pushed out to `VIEW_HEAD_CLEAR` from the eyes at `eye`. A
/// view turned half way round during the glide puts the head between where the
/// glide began (`from`) and the camera. A camera that a wall holds nearer the
/// eyes is the limit then, so the glide still ends where the camera is.
fn clear_of_head(place: [f32; 3], from: [f32; 3], to: [f32; 3], eye: [f32; 3]) -> [f32; 3] {
    let eye = Vec3::from_array(eye);
    let out = Vec3::from_array(place) - eye;
    let least = (VIEW_HEAD_CLEAR + 0.002).min(Vec3::from_array(to).distance(eye));
    if out.length() >= least {
        return place;
    }
    let back = (Vec3::from_array(from) - eye).normalize_or(Vec3::Z);
    (eye + out.normalize_or(back) * least).to_array()
}

/// Whether the camera at `place` is at the head for the view to turn: within
/// `VIEW_HEAD_CLEAR` (and the rounding of `short_of_head`) of any of `eyes`.
fn at_head(place: [f32; 3], eyes: &[[f32; 3]]) -> bool {
    let place = Vec3::from_array(place);
    eyes.iter()
        .any(|eye| place.distance(Vec3::from_array(*eye)) < VIEW_HEAD_CLEAR + 0.001)
}

/// The camera in use (`camera_tune::Kind`) this frame. `out` is whether the
/// character counts as having a weapon out, and `gun` is whether the weapon
/// readied is a gun, none while no weapon is readied. The camera `was` in use
/// stays while a weapon is only tucked away or swapped. It also stays the
/// default camera while the character gets up from a knockdown with its
/// weapons put away, which the sim counts as a weapon change.
fn camera_in_use(
    was: crate::camera_tune::Kind,
    out: bool,
    gun: Option<bool>,
) -> crate::camera_tune::Kind {
    use crate::camera_tune::Kind;
    match gun {
        _ if !out => Kind::Default,
        Some(true) => Kind::Guns,
        Some(false) => Kind::Melee,
        None => was,
    }
}

/// Whether `view` is in first person or headed there: a glide counts as
/// the view it is headed for (`ViewGlide`).
fn heads_first(view: &View) -> bool {
    match view.view_glide.map(|glide| glide.toward) {
        Some(Toward::Eyes | Toward::Settle) => true,
        Some(Toward::Out) => false,
        None => view.camera_mode == CameraMode::First,
    }
}

/// `view` turned into first person (`to_first`) or out of it, by the View
/// key, the zoom or a camera coming into use (`camera_tune::Enter`): the
/// camera glides there while First/Third Person Glide is on
/// (`camera_tune::VIEW_GLIDE`), else the view cuts. Whether the view is in
/// first person this frame: a glide starts in the view the camera stands
/// in, and turns where it passes the head (`VIEW_HEAD_CLEAR`).
fn turn_view(view: &mut View, to_first: bool) -> bool {
    // On a break the character cannot turn to where the camera looks, and a
    // combat mode's camera rig or a mod's camera places the camera itself. A
    // body without eyes has no first-person view to glide to. A walk to a
    // target turns the character itself, so it cannot turn to where the
    // camera looks for a glide in. The view cuts.
    let paused = (view.history.last()).is_some_and(|newest| newest.paused_by.is_some());
    let walked = to_first && view.piloted;
    // Under a `camera` command or in walk mode there is no shot to glide from.
    let shotless = view.fixed || view.last_shot.is_none();
    let placed = view.rigged || view.eyeless || shotless;
    if !view.tune.view_glide || paused || placed || walked {
        view.view_glide = None;
        return to_first;
    }
    let toward = if to_first { Toward::Eyes } else { Toward::Out };
    let near = view.camera_mode == CameraMode::First;
    view.view_glide = Some(ViewGlide {
        near,
        ..ViewGlide::new(toward)
    });
    near
}

/// What a glide between the views places the camera by (`place_camera`).
struct GlideEnds {
    /// The shot a glide into the eyes is headed for.
    eyes: TalkShot,
    /// The third-person camera's field of view, which a glide out of the
    /// eyes is headed for.
    third_fov: f32,
    /// Where the standing and the posed eyes are, for the glide to keep out
    /// of the head.
    heads: [[f32; 3]; 2],
}

/// How long the camera takes to glide into the melee camera's or the
/// guns' framing when the watched character readies that kind of weapon,
/// and to glide between them when it swaps one for the other (ms). The way
/// back to the default camera takes a single-bladed lightsaber's put-away
/// time instead (`saber_put_away_ms`), or this when that is unknown.
const GLIDE_MS: f32 = 500.0;

/// The longest the camera keeps a weapon's framing after a grenade thrown
/// over it, while the weapon comes out again (ms).
const GRENADE_KEEP_MS: f32 = 2000.0;
/// How long the camera keeps the melee camera's framing after a grenade
/// thrown with the weapons away, while the throw plays out (ms): about as
/// long as the throw's animation, after which a weapon readying it holstered
/// comes out again.
const GRENADE_THROW_MS: f32 = 700.0;
/// The longest the camera keeps a weapon's camera after a medpac or a
/// stim used over it, until the weapon counts as readied again (ms).
const ITEM_KEEP_MS: f32 = 500.0;

/// How long the camera holds its heading for the view to arrive there as
/// the character takes the orbit's turn (`View::pay_owed`, ms): a few
/// ticks of the snapshots' lag.
const OWED_MS: f32 = 250.0;
/// After that, the share of what is still owed eased out each second, as
/// a let-go orbit comes back (`camera_tune`).
const OWED_RETURN: f32 = 6.0;
/// Within this (degrees) the view has arrived, and nothing is owed.
const OWED_DONE: f32 = 0.5;

/// With Camera Glide Quick, as v0.25.0's guns camera did, how long the camera
/// takes into a weapon's camera (ms; Movie Duels' aiming camera takes 250),
/// and back out of it once the weapon is put away, slower: the fight is
/// over.
const GLIDE_IN_MS: f32 = 300.0;
const GLIDE_OUT_MS: f32 = 1200.0;

/// `blend` (0 to 1) moved toward 1 while `toward` holds, else toward 0,
/// over `GLIDE_MS`. A frame of no time (a restart) puts it at its end.
fn glide(blend: f32, toward: bool, frame_ms: f32) -> f32 {
    glide_over(blend, toward, frame_ms, GLIDE_MS)
}

/// `glide` as Camera Glide Quick moves it: toward 1 over `GLIDE_IN_MS`, toward
/// 0 over `GLIDE_OUT_MS`.
fn glide_in_out(blend: f32, toward: bool, frame_ms: f32) -> f32 {
    let over_ms = if toward { GLIDE_IN_MS } else { GLIDE_OUT_MS };
    glide_over(blend, toward, frame_ms, over_ms)
}

/// `glide`, its whole way taking `over_ms`.
fn glide_over(blend: f32, toward: bool, frame_ms: f32, over_ms: f32) -> f32 {
    let step = frame_ms / over_ms.max(1.0);
    match (toward, frame_ms > 0.0) {
        (true, true) => (blend + step).min(1.0),
        (false, true) => (blend - step).max(0.0),
        (on, false) => f32::from(u8::from(on)),
    }
}

/// How long a single-bladed lightsaber's put-away animation plays (ms):
/// the put-away move's animation at its own pace, held as the move's row
/// holds it (`sim::motion`'s `begin_saber_move`). A gun put away takes the
/// camera back over this time too, which reads as smoother than the
/// shorter glide. `GLIDE_MS` when the level's animations lack it (no JA
/// install).
fn saber_put_away_ms(level: &sim::Level) -> f32 {
    use sim::combat::saber::{Hold, Move};
    let row = Move::PUTAWAY.data();
    let info = level.anims().get(row.anim);
    let held = match row.hold {
        Hold::Active => info.move_hold_ms(1.0),
        Hold::Finish => info.length_ms(),
        Hold::Idle => 0,
    };
    if held > 0 { held as f32 } else { GLIDE_MS }
}

/// How many milliseconds of the lightsaber's put-away animation are left
/// for `fighter`, while it plays: the blade is off, the put-away move is the
/// saber's move, and the weapon's timer still runs (the put-away sets
/// it to the animation's length in `sim::motion`).
fn saber_putting_away(fighter: &sim::combat::Fighter) -> Option<f32> {
    let saber = &fighter.saber;
    let playing = !saber.on
        && saber.current_move == sim::combat::saber::Move::PUTAWAY
        && fighter.weapon_wait_ms > 0;
    playing.then_some(fighter.weapon_wait_ms as f32)
}

/// The camera's `blend` into the weapon's framing while a lightsaber's
/// put-away animation has `left_ms` to play. The camera starts back toward
/// the default camera as the animation starts and arrives as it ends: each
/// frame closes the share of the way left that the frame is of the time
/// left.
fn glide_with_put_away(blend: f32, left_ms: f32, frame_ms: f32) -> f32 {
    if frame_ms <= 0.0 || frame_ms >= left_ms {
        return 0.0;
    }
    blend * (1.0 - frame_ms / left_ms)
}

/// How long the camera takes to move most (63%) of the way to a new
/// shoulder (seconds): across in about a fifth of a second.
const SIDE_EASE: f32 = 0.07;
/// Nearer than this (units) to the shoulder asked for, the camera is there.
const SIDE_DONE: f32 = 0.05;

/// The camera keeps this far (units) under a ceiling, besides its own box.
const CEILING_MARGIN: f32 = 4.0;
/// How far past its wanted rise (units) the camera looks for a ceiling.
const CEILING_REACH: f32 = 40.0;
/// How far round the camera (units, in five rings of eight points) it looks
/// for a ceiling, so it has come down by the time a lower ceiling is over
/// it, whichever way the player sets off.
const CEILING_RINGS: [f32; 5] = [30.0, 60.0, 100.0, 150.0, 210.0];
/// How much a ceiling's height is raised (units) for each unit of its
/// distance from the camera's spot, so a low ceiling pulls the camera down
/// the more, the nearer it is.
const CEILING_SLOPE: f32 = 0.12;
/// A look up from a point that gets no higher than this (units) than it
/// starts is a point inside a wall, which says nothing of the ceiling.
const CEILING_INSIDE: f32 = 0.01;
/// A point round the camera stops this far (units) short of a wall, so the
/// look up does not graze it.
const CEILING_OFF_WALL: f32 = 6.0;
/// The search for the ceiling is made again once the aim point or the
/// place has moved this far (units), or the reach has changed by this much.
const CEILING_RESEARCH: f32 = 10.0;
/// How fast (units a second) the camera's rise comes down under a lower
/// ceiling and goes back up from under a higher one.
const RISE_DOWN: f32 = 24.0;
const RISE_UP: f32 = 28.0;
/// The nearest the ceiling's pull-in brings the camera (units), and how
/// many units it pulls in along the view for each unit of height it must
/// lose under a low ceiling.
const BOOM_LEAST: f32 = 40.0;
const PULL_PER_RISE: f32 = 3.0;

/// The ceiling `ceiling_rise` found where the camera stood: the aim point,
/// the place and how far up it looked, and how far over the aim point the
/// place may stand there.
#[derive(Clone, Copy)]
struct CeilingSearch {
    base: [f32; 3],
    place: [f32; 3],
    reach: f32,
    allowed: f32,
}

/// Where the crosshair looks this frame (the third-person camera's ray,
/// metres), none while a conversation or a fixed camera has the view
/// (`target_view`); and what the watched character uses, whose Reticle
/// option says whether the crosshair shows (`Hands`). While the character
/// may stand with Always Face Forward off (`camera_tune::Orbit::may_stand`),
/// the camera picks what to use along its own line, wherever it is turned.
#[derive(Resource, Default)]
pub struct Aim(pub Option<sim::target::Look>, pub Hands);

/// What the watched character uses, for the crosshair: each has its option
/// on the Reticle page (`ui::draw::RETICLES`). A medpac, a stim, an energy
/// shield or Security on a lock keeps what the character held when it was
/// used, as the camera does (`View::item_kept_ms`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hands {
    /// The weapons away.
    #[default]
    Away,
    /// A lightsaber, another melee weapon or the fists readied.
    Melee,
    /// A blaster readied, not aimed down its sights.
    Blaster,
    /// A blaster aimed down its sights: from the first frame it rises, not
    /// only once it is fully raised (`Shooting::aim`, `Shooting::aiming`).
    BlasterAds,
    /// A Force power under way (`casting`) with a weapon's camera: one
    /// used with the weapons away goes by `Away`.
    Force,
    /// A grenade readied.
    Grenade,
}

impl Hands {
    /// The Reticle page's setting that shows or hides the crosshair.
    pub fn setting(self) -> &'static str {
        match self {
            Hands::Away => ui::draw::RETICLE_AWAY,
            Hands::Melee => ui::draw::RETICLE_MELEE,
            Hands::Blaster => ui::draw::RETICLE_BLASTER,
            Hands::BlasterAds => ui::draw::RETICLE_BLASTER_ADS,
            Hands::Force => ui::draw::RETICLE_FORCE,
            Hands::Grenade => ui::draw::RETICLE_GRENADE,
        }
    }
}

/// Whether `fighter` is using a Force power at `now` (sim ms): a channel
/// under way (lightning, drain), its hand busy with a push, a pull, a mind
/// trick or a scripted power's cast, or a power paid for within the last
/// second (`ForceState::cast_pause_until`): a buff, a heal or a thrown
/// lightsaber, which take no time of their own. A grip's victim's hand
/// (`Choke`) is not its own power.
fn casting(fighter: &sim::combat::Fighter, now: u64) -> bool {
    use sim::combat::force::Gesture;
    let force = &fighter.force;
    force.channel.is_some()
        || force
            .hand
            .is_some_and(|(gesture, until)| gesture != Gesture::Choke && until > now)
        || force.cast_loop.is_some_and(|(_, _, ends)| ends > now)
        || force.cast_pause_until > now
}

/// Whether `fighter` is using a Force power of its own at `now` (sim ms),
/// which turns it to face where the camera looks: as `casting`, without the
/// hand's gesture alone. Its hand also goes up by itself as it resists
/// another's push or pull, and a power of its own sets `cast_pause_until`.
fn own_cast(fighter: &sim::combat::Fighter, now: u64) -> bool {
    let force = &fighter.force;
    force.channel.is_some()
        || force.cast_loop.is_some_and(|(_, _, ends)| ends > now)
        || force.cast_pause_until > now
}

/// Whether a conversation, a fixed camera or another player's view has the
/// camera this frame. The player's own camera modes, a side camera
/// included, leave it false.
#[derive(Resource, Default)]
pub struct CameraTaken(pub bool);

/// The set the view's drawing runs in, for what reads `Aim` after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Drawn;

/// This seat's remote droid as the view shows it this frame, from its own
/// predictions (`cast::remote_in`), for its model (`remote_view`): the
/// camera and the droid it follows move together.
#[derive(Resource, Default)]
pub struct OwnRemote(pub Option<sim::remote::Remote>);

/// This player's body model in the scene's models, for the screens' 3D
/// views (`gui_scene`).
#[derive(Resource, Default)]
pub struct OwnBody(pub Option<usize>);

/// The frame as the view drew it, for photo mode (`photo_mode`): the shot
/// the camera took (none while no one is looked through or a `camera`
/// command holds it), the soles of the character it follows (metres, game
/// space) and the player's own character.
#[derive(Resource, Default)]
pub struct ShotTaken {
    pub shot: Option<TalkShot>,
    pub soles: Vec3,
    pub me: Option<SimId>,
    /// Through the own eyes, the view angles the body holds its weapons and
    /// a readied grenade along (degrees). These are the sim's, without the
    /// free look's turn of the head (`camera_tune::Orbit::first`).
    pub held_view: Option<[f32; 3]>,
    /// The readied grenade hand published by `Cast::draw` for the local body
    /// looked through this frame, keyed by `SimId` so stale state never leaks.
    pub(crate) grenade_shown: Option<(SimId, crate::cast::GrenadeSeen)>,
}

fn own_body(
    view: Res<View>,
    own: Option<Res<crate::sim_host::OwnSeat>>,
    mut body: ResMut<OwnBody>,
) {
    let seat = own.map_or(sim::Seat(0), |own| own.0);
    let now = view.cast.body_of(seat);
    if body.0 != now {
        body.0 = now;
    }
}

/// What the screens know of the session's stances: its saber rules
/// (`ViewModel::session_rules`) and the skeletons offered for stance picks
/// (`ViewModel::stances`). Then the picks this player's game owes the host
/// (`stance_sets::wishes`), sent as `Action::PickStance`.
fn stance_picks(
    mut view: ResMut<View>,
    settings: Option<Res<crate::settings::Settings>>,
    ui: Option<ResMut<crate::ui_view::Ui>>,
    own: Option<Res<crate::sim_host::OwnSeat>>,
    outgoing: Option<ResMut<crate::loot::Outgoing>>,
) {
    let view = &mut *view;
    let Some(snapshot) = view.history.last() else {
        return;
    };
    let sets = view.level.anims().stances();
    if let Some(mut ui) = ui {
        let rules = Some(snapshot.saber_rules.name().to_string());
        if ui.vm.session_rules != rules {
            ui.vm.session_rules = rules;
        }
        let offered = sets.map_or_else(Vec::new, crate::stance_sets::offered_sets);
        if ui.vm.stances.len() != offered.len() {
            ui.vm.stances = offered
                .iter()
                .map(|folder| (folder.clone(), crate::stance_sets::title(folder)))
                .collect();
        }
    }
    let (Some(settings), Some(mut outgoing)) = (settings, outgoing) else {
        return;
    };
    let seat = own.map_or(sim::Seat(0), |own| own.0);
    let picks = crate::stance_sets::picks(settings.values());
    outgoing.0.extend(crate::stance_sets::wishes(
        snapshot,
        &view.level,
        seat,
        &picks,
        &mut view.stance_sent,
    ));
}

/// The set the characters' capsules are placed in for their shadows
/// (`cast_shadows`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShadowsCast;

/// A ragdoll's capsule is fitted to the inner 65% of its part's vertices
/// (`ragdoll::auto`). Its shadow is cast by a capsule `SHADOW_WIDER` times
/// as wide, and `SHADOW_WIDER_BY` metres more, so the shadow covers the
/// body's clothes and armour.
const SHADOW_WIDER: f32 = 1.3;
const SHADOW_WIDER_BY: f32 = 0.02;

/// A shadow capsule: the two ends of its segment and its radius.
type Capsule = (Vec3, Vec3, f32);

/// Each shown character's capsules where its bones are drawn this frame,
/// for the shadows (`shadows::Casters`). Its ragdoll's capsules ride on
/// their nodes. A character without a ragdoll casts as one capsule along
/// its model's longest side, as wide as the mean of the other two sides
/// (`shadows::capsule_of`). Each model's bounds are worked out once.
///
/// A body that a cut parted casts as one caster per piece: the body, and
/// each limb the cut took off with what still hangs on it. Each piece has
/// its own bounding sphere. As one caster, the sphere would reach from the
/// body to wherever the limb landed, metres away. The shader would then
/// test the body's capsules on every pixel in that wider sphere, and the
/// lamps inside it could not be fitted with a shadow tile (issue 371).
fn cast_shadows(
    (view, primary): (Option<Res<View>>, PrimaryScene),
    globals: Query<(&GlobalTransform, &InheritedVisibility)>,
    nodes: Query<&GlobalTransform>,
    mut casters: ResMut<crate::shadows::Casters>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut plain: Local<BTreeMap<usize, Option<(Vec3, Vec3)>>>,
    mut last_rev: Local<u64>,
) {
    let rev = primary.rev();
    if *last_rev != rev {
        *last_rev = rev;
        plain.clear();
    }
    casters.bodies.clear();
    let Some(view) = view else {
        casters.sight = None;
        return;
    };
    for (sim_id, root, model, body, doll, severed) in view.cast.shadow_bodies() {
        let Ok((placed, shown)) = globals.get(root) else {
            continue;
        };
        if !shown.get() {
            continue;
        }
        // Planar-sliced bodies emit per-island shadow casters directly from
        // live split solids in `ragdoll::World` so both halves cast accurate
        // shadows (even across straddling split torso/droid solids!).
        if let Some(id) = sim_id
            && let Some(doll_ref) = doll
            && let Some((solids, pos_nodes)) = view.cast.ragdolls.shadow_solids(id)
        {
            let mut by_island: Vec<(u8, Entity, Vec<Capsule>)> = Vec::new();
            for (island, orig_part, side, frame, solid) in solids {
                let (a, b, radius) = crate::shadows::capsule_of(&solid);
                let wa = crate::scene::to_bevy_world(frame.point(a), origin.as_deref());
                let wb = crate::scene::to_bevy_world(frame.point(b), origin.as_deref());
                let radius = radius * SHADOW_WIDER + SHADOW_WIDER_BY;
                let capsule = (wa, wb, radius);
                let caster_root = if island == 0 {
                    root
                } else {
                    let node_idx = doll_ref.template.parts[orig_part].node;
                    match side {
                        ragdoll::Side::Pos => pos_nodes
                            .and_then(|pn| pn.get(node_idx).copied().flatten())
                            .or_else(|| body.get(node_idx).copied())
                            .unwrap_or(root),
                        ragdoll::Side::Neg => body.get(node_idx).copied().unwrap_or(root),
                    }
                };
                match by_island.iter_mut().find(|(isl, ..)| *isl == island) {
                    Some((_, _, caps)) => caps.push(capsule),
                    None => by_island.push((island, caster_root, vec![capsule])),
                }
            }
            for (island, caster_root, capsules) in by_island {
                casters.bodies.push(crate::shadows::Caster {
                    root: caster_root,
                    model,
                    capsules,
                    limb: island != 0,
                });
            }
            continue;
        }
        let capsules = match doll {
            Some(doll) => {
                let parts = &doll.template.parts;
                let piece = |part| crate::ragdolls::piece_of(|p| parts[p].parent, severed, part);
                let mut pieces: Vec<(usize, Vec<Capsule>)> = Vec::new();
                for (index, part) in parts.iter().enumerate() {
                    let Some(node) = body.get(part.node).and_then(|&n| nodes.get(n).ok()) else {
                        continue;
                    };
                    let (a, b, radius) = crate::shadows::capsule_of(&part.solid);
                    let scale = node.affine().matrix3.x_axis.length();
                    let radius = radius * scale * SHADOW_WIDER + SHADOW_WIDER_BY;
                    let capsule = (node.transform_point(a), node.transform_point(b), radius);
                    let first = piece(index);
                    match pieces.iter_mut().find(|(at, _)| *at == first) {
                        Some((_, capsules)) => capsules.push(capsule),
                        None => pieces.push((first, vec![capsule])),
                    }
                }
                // The body's own piece, the one of its root part, keeps the
                // body's root. A limb's piece is told apart from it by the
                // node of its first part (`shadows::Caster::root`).
                let (own, limbs): (Vec<_>, Vec<_>) =
                    pieces.into_iter().partition(|&(first, _)| first == 0);
                for (first, capsules) in limbs {
                    let Some(&node) = body.get(parts[first].node) else {
                        continue;
                    };
                    casters.bodies.push(crate::shadows::Caster {
                        root: node,
                        model,
                        capsules,
                        limb: true,
                    });
                }
                // With no node drawn for its root part, the body casts
                // nothing of its own.
                own.into_iter().flat_map(|(_, capsules)| capsules).collect()
            }
            None => {
                let bounds = *plain.entry(model).or_insert_with(|| {
                    let placed = primary.get()?.models.get(model)?;
                    crate::scene::local_bounds(placed)
                });
                let Some((low, high)) = bounds else { continue };
                let (a, b, radius) = crate::shadows::capsule_of(&ragdoll::Solid::Cuboid {
                    centre: (low + high) * 0.5,
                    turn: Quat::IDENTITY,
                    half: (high - low) * 0.5,
                });
                let scale = placed.affine().matrix3.x_axis.length();
                vec![(
                    placed.transform_point(a),
                    placed.transform_point(b),
                    radius * scale,
                )]
            }
        };
        casters.bodies.push(crate::shadows::Caster {
            root,
            model,
            capsules,
            limb: false,
        });
    }
    casters.sight = Some(crate::shadows::Sight {
        level: view.level.clone(),
        doors: view.history.last().and_then(|s| view.level.states_in(s)),
    });
}

/// The lit blades in hand drawn this frame, for the walls they meet
/// (`blade_fx`).
fn wielders(view: Res<View>, mut wielders: ResMut<crate::blade_fx::Wielders>) {
    wielders.0.clear();
    for (id, blades) in view.cast.blades_in_hand() {
        wielders
            .0
            .extend(blades.iter().map(|&(slot, spec)| (id, slot, spec)));
    }
}

#[derive(Resource)]
pub struct View {
    pub cast: Cast,
    level: sim::Level,
    camera_mode: CameraMode,
    /// Recent snapshots, oldest first, and the last one followed.
    history: Vec<Arc<Snapshot>>,
    followed: Option<u64>,
    render_ms: f64,
    started: bool,
    camera: ThirdPerson,
    /// The watched character's weapons are put away (none readied, no swap
    /// under way, no grenade readied).
    holstered: bool,
    /// A grenade is readied in the watched character's hand: it faces where
    /// the camera looks to throw by the crosshair, whatever Always Face
    /// Forward says.
    grenade: bool,
    /// The watched character is using a Force power (`own_cast`): it faces
    /// where the camera looks, whatever Always Face Forward says, as a
    /// swing or a shot does (`camera_tune::Orbit`).
    casting: bool,
    /// The camera in use (`camera_tune::Kind`): its Always Face Forward
    /// says whether the character may stand while the camera turns around
    /// it (`camera_tune::Orbit::may_stand`), and its starting view counts
    /// as it comes into use (`entered`).
    kind: crate::camera_tune::Kind,
    /// `kind` was worked out with the watched character drawn at least once
    /// in this place. Before that no weapon counts as readied, and no camera
    /// comes into use (`view_keys`).
    kind_known: bool,
    /// The camera the view last came into (`view_keys`): none before the
    /// first frame.
    entered: Option<crate::camera_tune::Kind>,
    /// The run was started with a view of its own (`--camera`), which its
    /// first camera keeps.
    camera_asked: bool,
    /// The view is still that one, so the settings do not keep it: the player
    /// has not switched views, and no camera has started in another one.
    view_unsaved: bool,
    /// The view the default camera was in when a weapon's camera came into
    /// use, while one is: what the default camera remembers once it is no
    /// longer set to keep the current view.
    unarmed_view: Option<bool>,
    /// The own body has no eyes to look through (a droid without a head):
    /// first person shows the third-person camera, so the view cuts.
    eyeless: bool,
    /// A combat mode's camera rig or a mod's camera places the camera: the
    /// view cuts between first and third person.
    rigged: bool,
    /// A walk to a target or a revive's hold steers the character
    /// (`camera_tune::Orbit::piloted`).
    piloted: bool,
    /// The player holds the orbit key (`camera_tune::Orbit::held`).
    orbit_held: bool,
    /// A screen or the console is open. A glide between the views waits
    /// until it closes, as the view cannot turn meanwhile.
    screen_open: bool,
    /// How long the camera has kept a weapon's framing for a grenade thrown
    /// over it while the weapon comes out again (ms, `third_person`).
    grenade_kept_ms: Option<f32>,
    /// What the watched character uses, for the crosshair (`Aim`, `Hands`).
    hands: Hands,
    /// The camera was a weapon's last frame: an item in use keeps it so.
    was_armed: bool,
    /// How long the camera has kept a weapon's camera since an item use
    /// over it ended, while the weapon counts as readied again (ms).
    item_kept_ms: Option<f32>,
    /// The camera the options ask for, and its turn around the watched
    /// character while the orbit key is held (yaw, pitch over the view).
    tune: crate::camera_tune::CameraTune,
    /// Whether the player's options stand (`tune`, the zoom): in a window,
    /// or a headless run named a settings file; else JA's camera.
    tuned: bool,
    orbit: [f32; 2],
    /// The player is locked on (`lock_on`): the camera turns round the
    /// character by the lock's give, and still aims along its own line.
    locked: bool,
    /// The lock's own camera yaw while locked on (degrees,
    /// `lock_on::LockOn::camera_yaw`): the third-person camera looks along it
    /// each frame, whatever the view's yaw has reached.
    lock_yaw: Option<f32>,
    /// How far the camera has eased into its lock-on framing, from 0 to 1
    /// (`LOCK_HEIGHT`).
    lock_framing: f32,
    /// The lock point while locked on (the game's space, metres,
    /// `lock_on::LockOn::point`).
    lock_point: Option<[f32; 3]>,
    /// How far back the camera stands for the lock, as a share of its range:
    /// 1 unless it must stand further back (`lock_reach`).
    lock_reach: f32,
    /// Lock-on found no enemy and brings the camera back behind the
    /// character (`lock_on::LockOn::recentring`): the free camera follows the
    /// orbit it eases, not its own heading.
    recentring: bool,
    /// The character may stand with Always Face Forward off
    /// (`camera_tune::Orbit::may_stand`) and nothing turns it to face where
    /// the camera looks: no attack, block or aim (`Orbit::facing`), no
    /// grenade readied or Force power under way but on a walk to a target,
    /// and no glide into first person. The camera then aims along its own
    /// line, turned or not.
    loose: bool,
    /// While `loose`, the camera's own heading (yaw, degrees): turned only
    /// by the mouse and the right stick (`looked`), never by the character
    /// turning under it as it runs, so the camera cannot wobble as the view
    /// catches up with each of the stick's small turns. None while not loose.
    free_heading: Option<f32>,
    /// The mouse's and the right stick's turn of the camera's yaw since the
    /// camera last took it (degrees).
    looked: f32,
    /// While `loose` and settled (no turn handed to the character still
    /// being caught up with), how far the camera's own heading lies from
    /// the view it follows (yaw, degrees). The orbit the movement keys aim
    /// by (`camera_tune::Orbit::yaw`) takes it while the character stands
    /// (`settle_orbit`), so a turn of the view the camera did not follow (a
    /// script's facing, a snap) never sends the character off sideways.
    free_orbit: Option<f32>,
    /// A turn just handed to the character (`camera_tune::Orbit::hand`)
    /// and the camera not holding its heading for it yet: the mouse's
    /// turns since (yaw and pitch), for the heading to take.
    handed: Option<[f32; 2]>,
    /// The heading the camera holds (yaw and pitch) while the view it
    /// follows catches up with the character's turn, and for how long it
    /// has held it (ms, `pay_owed`).
    hold: Option<([f32; 2], f32)>,
    /// What the camera adds to the view this frame (yaw and pitch): the
    /// way to the heading held, or what is left of it easing out.
    owed: [f32; 2],
    /// The view (yaw and pitch) the camera followed last frame, and the
    /// orbit it added to it.
    seen_view: Option<([f32; 2], [f32; 2])>,
    /// The shoulder swapped to the other side (`Action::SwapShoulder`).
    swapped: bool,
    /// The camera goes straight to where it should be this frame, with no
    /// chase or easing (`follow_camera` at no frame time): while the view
    /// turns onto an object stepped to (`target_view::LookTurn`).
    snap_camera: bool,
    /// The third-person camera had the view last frame: the own player's,
    /// no conversation's, the own eyes' or a fixed one's.
    following: bool,
    /// The camera gliding into the own eyes or out of them, as the player
    /// switches views or a camera coming into use starts in the other view
    /// (`ViewGlide`).
    view_glide: Option<ViewGlide>,
    /// The camera's shot last frame, where a glide starts from.
    last_shot: Option<TalkShot>,
    /// The own character in the newest snapshot, and what the sim added to
    /// its look there (`MotionState::view_offset`), with the pitch it looks
    /// at.
    view_offset: Option<(SimId, [i16; 3], f32)>,
    /// The player looked through the own eyes last frame. The orbit key
    /// then turns the head alone (`camera_tune::Orbit::first`).
    own_eyes: bool,
    first: FirstPerson,
    /// A `camera` command took the camera: it stays where it was put.
    fixed: bool,
    /// The trace file and the nodes it follows.
    trace: Option<(std::io::BufWriter<std::fs::File>, Vec<usize>)>,
    /// The doors' collision states in the latest snapshot.
    doors: Option<Vec<u8>>,
    /// The scene swap this view was built for.
    generation: u32,
    /// The scene's models by index: root and node entities.
    models: Vec<Option<(Entity, Vec<Entity>)>>,
    /// Seat 0's character, and the characters posed last frame.
    me: Option<SimId>,
    /// Whom the camera follows: `me`, else while the seat watches (I30 P3)
    /// the party member `follow` picks (`camera_subject`).
    watched: Option<SimId>,
    /// `watched` while the seat watches (its own body down or none), else
    /// none (`dialogue_view::Watching`).
    watching: Option<SimId>,
    follow: usize,
    close: Vec<SimId>,
    /// The last frames' times (ms).
    frames: VecDeque<f32>,
    /// A joined player's own predictions (none in solo or as the host).
    own: OwnTimeline,
    /// The keyframed sounds the figures passed since the last frame: each
    /// with whose, where (units) and when (the view's ms).
    keyed: Vec<(asset_ja::events::Keyed, (SimId, Vec3, f32))>,
    /// The dialog camera's shot as its line set it up (`talk_camera`), and
    /// the sides it chose for its conversation's pairs (`Sides::side`).
    dialog_shot: std::sync::Mutex<Option<DialogShot>>,
    sides: std::sync::Mutex<Sides>,
    /// Per-character filtered vertical head drop for dialog framing
    /// (`(held_drop, target_drop, last_ms)`), suppressing breathing jitter
    /// while still lowering for crouched/combat stances.
    head_drops: std::sync::Mutex<std::collections::HashMap<SimId, (f32, f32, f64)>>,
    /// Cutscene stunt clips taken out of their models, by model and clip.
    stunt_clips: std::sync::Mutex<StuntClips>,
    /// The copies of stunt clips that a hung head plays
    /// (`stunt_head_clip`), by stunt model, clip and head model.
    stunt_head_clips: std::sync::Mutex<StuntHeadClips>,
    /// How far each participant's stunt clip was heard (`stage_stunts`).
    stunts_heard: StuntsHeard,
    /// The staged line shown last frame (`staged_line`).
    staged: Option<(String, u32, u64)>,
    /// The module's creatures gone from the world, their bodies hidden, and
    /// those bodies' roots.
    departed: BTreeMap<u32, Option<Entity>>,
    /// What the hidden scenes that the player left keep.
    elsewhere: Left<InScene>,
    /// Stance picks already sent per body (`stance_picks`).
    stance_sent: std::collections::BTreeMap<SimId, (u8, u64)>,
}

/// What this view keeps for a hidden scene (`left_scenes`).
#[derive(Default)]
struct InScene {
    cast: cast::InScene,
    /// The scene's models for `Cast::make_ready`, as in `View::models`.
    models: Vec<Option<(Entity, Vec<Entity>)>>,
    /// Its blades to retire once it is shown again.
    retired: Vec<usize>,
    /// Its seats dressed again whose new bodies are not hung yet.
    redressed: Vec<crate::wardrobe::Redress>,
}

impl View {
    /// Returns the active scene's character cast.
    pub fn cast(&self) -> &Cast {
        &self.cast
    }
}

/// A joined player's own character, ahead of the host's snapshots: its
/// predictions, its independent monotonic render clock, the correction,
/// and the last one followed.
#[derive(Default)]
struct OwnTimeline {
    active: bool,
    history: Vec<Arc<Snapshot>>,
    render_ms: f64,
    target_ms: f64,
    started: bool,
    correction: [f32; 3],
    followed: Option<u64>,
    /// The bodies the own swing has met so far, and the contacts found
    /// since the last frame.
    cut: Vec<SimId>,
    contacts: Vec<Contact>,
    /// The own shots and bolts found since the last frame.
    shots: Vec<Shot>,
    bolts: Vec<(u64, sim::combat::Missile)>,
    /// Predictions that changed what the own character's legs or torso
    /// play at a tick already shown (a rewind with the host's verdict):
    /// how many, and the latest (the own ms, what was shown, what is).
    rewrites: u64,
    rewritten: VecDeque<(u64, String, String)>,
}

impl OwnTimeline {
    /// The own character at its independent timeline's `render_ms`, while
    /// predictions come.
    fn at(&self, me: Option<SimId>) -> Option<Own<'_>> {
        Some(Own {
            id: me.filter(|_| self.active)?,
            history: &self.history,
            ms: self.render_ms,
            correction: self.correction,
        })
    }
}

/// C20: where the own blades (`me`), from `before` to `now` (its
/// predictions a tick apart), cut the others as drawn when `now` shows
/// (`history` at that ms); each body once a swing (`cut`, the bodies met
/// so far, cleared as a swing ends or another begins).
fn own_contacts(
    (level, doors): (&sim::Level, Option<&[u8]>),
    (history, ms): (&[Arc<Snapshot>], f64),
    me: SimId,
    (before, now): (&Snapshot, &Snapshot),
    cut: &mut Vec<SimId>,
) -> Vec<Contact> {
    let (Some(was), Some(is)) = (cast::entity(before, me), cast::entity(now, me)) else {
        return Vec::new();
    };
    let (Some(old), Some(f), Some(ps)) = (
        was.fighter.as_ref(),
        is.fighter.as_ref(),
        is.player.as_ref(),
    ) else {
        return Vec::new();
    };
    let same_swing = old.swing.saber_move == f.swing.saber_move && old.swing.flip == f.swing.flip;
    if !same_swing || f.trails.iter().all(Option::is_none) {
        cut.clear();
    }
    let near = |origin: [f32; 3]| {
        let d = sim::math::sub(origin, ps.origin);
        sim::math::dot(d, d) <= CONTACT_NEAR * CONTACT_NEAR
    };
    let bodies = bodies_as_drawn(level, (history, ms), is, near);
    if bodies.is_empty() {
        return Vec::new();
    }
    let sheet = cast::sheet(is, &Instances::in_snapshot(level, now));
    let cuts = sim::seen_cuts(level, doors, (ps, &sheet), old, f, now.time_ms, &bodies);
    // Multi-swing moves (katas, spins, butterflies, two-bladed jumps) pass
    // through a body several times in one swing: once a body is no longer
    // cut this step, drop it from `cut` so the next pass sparks again.
    if f.swing.saber_move.several_swings() {
        cut.retain(|victim| cuts.iter().any(|(v, _, _)| v == victim));
    }
    let mut contacts = Vec::new();
    for (victim, point, _) in cuts {
        if cut.contains(&victim) {
            continue;
        }
        cut.push(victim);
        contacts.push(Contact {
            by: me,
            victim,
            point: Vec3::from_array(point),
        });
    }
    contacts
}

/// The bodies of the others that `me` (as `is`) may strike, as drawn at
/// `ms` in `history`, those `near` only: with friendly fire off, a party
/// member's blades and shots pass through the party's (`Targets::met_by`).
fn bodies_as_drawn(
    level: &sim::Level,
    (history, ms): (&[Arc<Snapshot>], f64),
    is: &sim::EntityState,
    near: impl Fn([f32; 3]) -> bool,
) -> Vec<collision::Body> {
    let Some(shown) = history.last() else {
        return Vec::new();
    };
    let spares = level.friendly_fire() == FriendlyFire::Off && shown.in_party(is);
    let instances = Instances::in_snapshot(level, shown);
    shown
        .entities
        .iter()
        .filter(|e| e.id != is.id && e.fighter.is_some() && !shown.away(e))
        .filter(|e| !(spares && shown.in_party(e)))
        .filter_map(|e| cast::blended(history, e.id, ms).map(|at| (e, at)))
        .filter(|(_, at)| at.alive && near(at.origin))
        .map(|(e, at)| {
            let mut stands = at.state;
            stands.origin = at.origin;
            sim::body(e.id, &stands, sim::bulk_of(instances.of_entity(e)))
        })
        .collect()
}

/// The nodes a trace follows.
const TRACED: [&str; 11] = [
    "pelvis_g",
    "head_g",
    "lhand_g",
    "rhand_g",
    "lfoot_g",
    "rfoot_g",
    "torsoupr_g",
    "lbicep_g",
    "rbicep_g",
    "lforearm_g",
    "rforearm_g",
];

/// In an app that has the play view (`PlayViewPlugin`), whatever its
/// rendering hub. A rendering system reads it to add its effects of play.
#[derive(Resource)]
pub struct PlayViewAdded;

impl<H: crate::model_spawn::RenderHub> Plugin for PlayViewPlugin<H> {
    fn build(&self, app: &mut App) {
        app.insert_resource(PlayViewAdded);
        crate::camera_trace::add(app);
        app.add_plugins(crate::loose_parts::LoosePartsPlugin);
        // Empty until a session is installed; the sounds read them meanwhile.
        app.init_resource::<Guns>()
            .init_resource::<crate::headgear::TalkHides>()
            .init_resource::<crate::shadows::Casters>()
            .init_resource::<BodyRoots>()
            .init_resource::<BodyHeights>()
            .init_resource::<BodyHeads>()
            .init_resource::<crate::made::MineDomes>()
            .init_resource::<crate::going_view::Fading>()
            .init_resource::<Cues>()
            .init_resource::<crate::dismemberment::Cuts>()
            .init_resource::<crate::dismemberment::DismemberPunch>()
            .init_resource::<OwnBody>()
            .init_resource::<ShotTaken>()
            .init_resource::<OwnRemote>()
            .init_resource::<Aim>()
            .init_resource::<CameraTaken>()
            .init_resource::<crate::camera_tune::OwnNear>()
            .init_resource::<first_person::Eyes>()
            .add_systems(Update, own_body.run_if(resource_exists::<View>))
            .add_systems(Update, stance_picks.run_if(resource_exists::<View>))
            .add_systems(
                PostUpdate,
                first_person::unseen_layers
                    .after(Drawn)
                    .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
            )
            .add_systems(
                PostUpdate,
                cast_shadows
                    .in_set(ShadowsCast)
                    .after(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                PostUpdate,
                wielders
                    .run_if(resource_exists::<View>)
                    .after(Drawn)
                    .before(crate::scene::BladesDrawn),
            )
            .add_systems(
                PostUpdate,
                // Made creatures spawned before the view looks for them. The
                // cuts are undone before and applied after
                // (`severing::SeveringPlugin`).
                (
                    crate::armory::arm::<H>,
                    crate::headgear::note_talks,
                    crate::made::track::<H>,
                    crate::wardrobe::dress::<H>,
                    follow_keys,
                    view_keys,
                    draw.in_set(Drawn),
                    prepare_hidden,
                )
                    .chain()
                    .run_if(resource_exists::<View>)
                    .after(crate::dismemberment::CutsUndone)
                    .before(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::asset::AssetEventSystems),
            )
            // A mine's blast, seen and heard as the sim tells of it.
            .add_systems(
                Update,
                crate::made::exploded
                    .run_if(resource_exists::<View>)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .run_if(resource_exists::<crate::made::Exploded>)
                    .run_if(resource_exists::<crate::ambience::HeardAt>),
            )
            .add_systems(
                PostUpdate,
                crate::sim_blades::show
                    .run_if(resource_exists::<SimBlades>)
                    .after(crate::scene::BladesDrawn)
                    .before(bevy::asset::AssetEventSystems),
            )
            .add_systems(
                PostUpdate,
                crate::anim_audit_log::write
                    .run_if(resource_exists::<AuditLog>)
                    .after(crate::scene::BladesDrawn),
            );
    }
}

/// The view of a session, put into `app`.
pub fn install(app: &mut World, setup: PlayViewSetup) {
    {
        let trace = setup.trace.as_ref().and_then(|path| {
            use std::io::Write as _;
            let names = setup.body_rigs.first()?.node_names();
            let found: Vec<(&str, usize)> = TRACED
                .iter()
                .filter_map(|t| Some((*t, names.iter().position(|n| n.eq_ignore_ascii_case(t))?)))
                .collect();
            let nodes: Vec<usize> = found.iter().map(|f| f.1).collect();
            let mut file = std::io::BufWriter::new(std::fs::File::create(path).ok()?);
            let header: Vec<String> = found
                .iter()
                .map(|(t, _)| *t)
                .chain(asset_ja::rig::JA_ARMS)
                .enumerate()
                .flat_map(|(i, t)| {
                    let ja = if i < found.len() { "" } else { "ja_" };
                    ["x", "y", "z"].map(|a| format!("{ja}{t}_{a}"))
                })
                .collect();
            writeln!(file, "ms,legs,torso,{},correction", header.join(",")).ok()?;
            Some((file, nodes))
        });
        app.init_resource::<Hitboxes>();
        // In a window the player's choice stands; headless runs take JA's
        // camera unless a settings file is named for them (`KJK_SETTINGS`).
        let windowed = app
            .get_resource::<crate::scene::Headless>()
            .is_some_and(|headless| !headless.0)
            || std::env::var_os("KJK_SETTINGS").is_some();
        let chose_first = app
            .get_resource::<crate::settings::Settings>()
            .is_some_and(crate::settings::Settings::first_person);
        let camera_asked = setup.camera.is_some();
        let camera_mode = setup.camera.unwrap_or(if windowed && chose_first {
            CameraMode::First
        } else {
            CameraMode::Third
        });
        let mut cast = Cast::new(
            setup.rig,
            cast::Bodies {
                at: setup.bodies,
                seats: setup.seats,
                dressed: BTreeMap::new(),
            },
            setup.body_rigs,
            setup.wields,
        );
        cast.set_force_odyssey_driver(setup.odyssey_driver);
        cast.set_ja_available(setup.ja_available);
        app.insert_resource(View {
            cast,
            level: setup.level,
            camera_mode,
            history: Vec::new(),
            followed: None,
            render_ms: 0.0,
            started: false,
            camera: ThirdPerson::default(),
            tune: crate::camera_tune::CameraTune::default(),
            tuned: windowed,
            orbit: [0.0; 2],
            locked: false,
            lock_yaw: None,
            lock_framing: 0.0,
            lock_point: None,
            lock_reach: 1.0,
            recentring: false,
            loose: false,
            free_heading: None,
            looked: 0.0,
            free_orbit: None,
            handed: None,
            hold: None,
            owed: [0.0; 2],
            seen_view: None,
            swapped: false,
            snap_camera: false,
            following: false,
            view_glide: None,
            last_shot: None,
            view_offset: None,
            own_eyes: false,
            holstered: true,
            grenade: false,
            casting: false,
            kind: crate::camera_tune::Kind::Default,
            kind_known: false,
            entered: None,
            camera_asked,
            view_unsaved: camera_asked,
            unarmed_view: None,
            eyeless: false,
            rigged: false,
            piloted: false,
            orbit_held: false,
            screen_open: false,
            grenade_kept_ms: None,
            hands: Hands::Away,
            was_armed: false,
            item_kept_ms: None,
            first: FirstPerson::default(),
            fixed: false,
            trace,
            doors: None,
            generation: 0,
            models: Vec::new(),
            me: None,
            watched: None,
            watching: None,
            follow: 0,
            close: Vec::new(),
            frames: VecDeque::with_capacity(FRAMES_KEPT),
            own: OwnTimeline::default(),
            keyed: Vec::new(),
            stunt_clips: std::sync::Mutex::default(),
            stunt_head_clips: std::sync::Mutex::default(),
            stunts_heard: StuntsHeard::default(),
            staged: None,
            departed: BTreeMap::new(),
            elsewhere: Left::default(),
            stance_sent: std::collections::BTreeMap::new(),
            dialog_shot: std::sync::Mutex::default(),
            sides: std::sync::Mutex::default(),
            head_drops: std::sync::Mutex::default(),
        });
        crate::minigame_view::install(app, setup.made.installer.clone());
        crate::script_fx::install(app, setup.made.installer.clone());
        crate::blaster_view::install(app, setup.made.installer.clone());
        crate::video_effect::install(app, setup.made.installer.clone());
        crate::grenade_view::install(app, setup.made.installer.clone());
        app.insert_resource(crate::armory::Armory::new(setup.armory));
        app.insert_resource(crate::made::Made::new(setup.made));
        app.insert_resource(crate::wardrobe::Wardrobe::new(setup.wardrobe));
        app.init_resource::<Rearms>();
        if setup.sim_blades {
            app.init_resource::<SimBlades>();
        }
        if let Some(path) = &setup.audit_log {
            match AuditLog::create(path) {
                Ok(log) => {
                    app.insert_resource(log);
                }
                Err(error) => eprintln!("--audit-log {}: {error}", path.display()),
            }
        }
    }
}

/// Tears down play view and all play-side visual/FX/cloth sub-systems when
/// returning to the main menu in-process.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<View>();
    world.remove_resource::<Hitboxes>();
    world.remove_resource::<crate::armory::Armory>();
    world.remove_resource::<crate::made::Made>();
    world.remove_resource::<crate::wardrobe::Wardrobe>();
    world.remove_resource::<SimBlades>();
    world.remove_resource::<AuditLog>();
    crate::minigame_view::uninstall(world);
    crate::script_fx::uninstall(world);
    crate::blaster_view::uninstall(world);
    crate::video_effect::uninstall(world);
    crate::grenade_view::uninstall(world);
    crate::teardown::run(world, crate::teardown::Step::Cuts);
    crate::landing_fx::uninstall(world);
    crate::shot_fx::uninstall(world);
    crate::power_fx::uninstall(world);
    crate::blasts::Blasts::uninstall(world);
    crate::teardown::run(world, crate::teardown::Step::Remote);
    crate::loose_parts::uninstall(world);
    crate::teardown::run(world, crate::teardown::Step::PlayEffects);

    if let Some(mut r) = world.get_resource_mut::<Guns>() {
        *r = Guns::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::headgear::TalkHides>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<BodyRoots>() {
        *r = BodyRoots::default();
    }
    if let Some(mut r) = world.get_resource_mut::<BodyHeights>() {
        *r = BodyHeights::default();
    }
    if let Some(mut r) = world.get_resource_mut::<BodyHeads>() {
        *r = BodyHeads::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::made::MineDomes>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::going_view::Fading>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<OwnBody>() {
        *r = OwnBody::default();
    }
    if let Some(mut r) = world.get_resource_mut::<ShotTaken>() {
        *r = ShotTaken::default();
    }
    if let Some(mut r) = world.get_resource_mut::<OwnRemote>() {
        *r = OwnRemote::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Aim>() {
        *r = Aim::default();
    }
    if let Some(mut r) = world.get_resource_mut::<CameraTaken>() {
        *r = CameraTaken::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::camera_tune::OwnNear>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<crate::camera_tune::Orbit>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<first_person::Eyes>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Rearms>() {
        *r = Default::default();
    }
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Where the camera's 4-unit box from `from` to `to` (units) stops in the
/// level with its doors, if short.
fn stop_short(walls: (&sim::Level, Option<&[u8]>), from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    stop_short_by(walls, CAMERA_BOX, from, to)
}

/// Where a camera's box of half size `size` (units) from `from` to `to`
/// (units) stops in the level with its doors, if short.
fn stop_short_by(
    (level, doors): (&sim::Level, Option<&[u8]>),
    size: f32,
    from: [f32; 3],
    to: [f32; 3],
) -> [f32; 3] {
    let metres = |v: [f32; 3]| v.map(|x| x * UNIT);
    let extents = Extents {
        mins: [-size * UNIT; 3],
        maxs: [size * UNIT; 3],
    };
    let hit = level.with_unremembered(doors, |world| {
        world.trace(
            metres(from),
            metres(to),
            &extents,
            Contents::SOLID | Contents::PLAYER_CLIP,
        )
    });
    if hit.fraction < 1.0 {
        lerp(from, to, hit.fraction)
    } else {
        to
    }
}

/// `d` with its sideways offset from `ideal` taken out: whatever lagged
/// across the view (along `right`) is put back on the line through the
/// ideal point.
fn onto_line(d: [f32; 3], ideal: [f32; 3], right: [f32; 3]) -> [f32; 3] {
    let off: f32 = (0..3).map(|k| (d[k] - ideal[k]) * right[k]).sum();
    std::array::from_fn(|k| d[k] - off * right[k])
}

/// `ideal` with `keep` of the way back to `old` left: a damped chase.
fn chase(ideal: [f32; 3], old: [f32; 3], keep: f32) -> [f32; 3] {
    std::array::from_fn(|k| ideal[k] - keep * (ideal[k] - old[k]))
}

/// The third-person camera's framing. The weapon's framing is `gun` of the
/// way (0 to 1, eased here) from the melee camera's framing to the guns'.
/// The camera goes `armed` of the way from the default camera's framing to
/// the weapon's. A swap from one weapon to the other moves `gun` alone, so
/// the camera glides straight between the two and never through the
/// default camera, and two cameras with the same settings do not move. A
/// camera that uses the default camera's settings has the default
/// framing. The `watched` body's raise of its gun (`Shooting::aim_share`)
/// then takes it as far into the aimed framing (`Framing::aimed`), eased
/// the way the aim pose eases it. A raise by a special shot (`special`, 0
/// to 1, `cast::Figure::special_raise`) takes it there too, when it is the
/// further of the two.
fn watched_framing(
    tune: &crate::camera_tune::CameraTune,
    (armed, gun): (f32, f32),
    watched: Option<&sim::combat::Fighter>,
    special: f32,
) -> crate::camera_tune::Framing {
    let own = tune.framing;
    let raised = watched
        .filter(|fighter| fighter.alive())
        .map_or(0.0, |fighter| fighter.shooting.aim_share())
        .max(special);
    let eased = crate::aim_pose::eased;
    let weapon = tune
        .melee
        .unwrap_or(own)
        .toward(tune.gun.unwrap_or(own), eased(gun));
    own.toward(weapon, eased(armed)).aimed(eased(raised))
}

/// The shoulder eases toward `shoulder` (units, left below 0) over
/// `frame_ms`.
fn ease_side(camera: &mut ThirdPerson, shoulder: f32, frame_ms: f32) {
    let ease = 1.0 - (-frame_ms / 1000.0 / SIDE_EASE).exp();
    let left = shoulder - camera.side;
    // The last of the way taken at once: the side reaches what was asked.
    camera.side = if frame_ms <= 0.0 || left.abs() < SIDE_DONE {
        shoulder
    } else {
        camera.side + left * ease
    };
}

/// The search of `ceiling_rise`: how far over `base` the place may stand
/// under the ceiling found over the spots and round them, at most `reach`.
/// Round the spot without the shoulder it looks only over the spot itself,
/// since the rings round the place cover the ground beside it. Each spot is
/// reached by a level trace from `base`, so a wall or a slope between them
/// stops the search on the player's side of it.
fn search_ceiling(
    (base, place, without_shoulder): ([f32; 3], [f32; 3], [f32; 3]),
    reach: f32,
    trace: &dyn Fn([f32; 3], [f32; 3]) -> [f32; 3],
) -> f32 {
    let mut allowed = reach;
    let mut look_up = |from: [f32; 3], away: f32| {
        let hit = trace(from, [from[0], from[1], base[2] + reach]);
        if hit[2] > base[2] + CEILING_INSIDE {
            let limit = hit[2] - base[2] - CEILING_MARGIN + CEILING_SLOPE * away;
            allowed = allowed.min(limit);
        }
    };
    for (spot, rings) in [(place, true), (without_shoulder, false), (base, true)] {
        let start = trace(base, [spot[0], spot[1], base[2]]);
        look_up(start, 0.0);
        for radius in CEILING_RINGS.into_iter().filter(|_| rings) {
            for point in 0..8 {
                let turn = std::f32::consts::FRAC_PI_4 * point as f32;
                let on_ring = [
                    start[0] + radius * turn.cos(),
                    start[1] + radius * turn.sin(),
                    base[2],
                ];
                let end = trace(start, on_ring);
                let walked = sim::math::flat_distance(start, end);
                if walked > CEILING_OFF_WALL {
                    let stop = (walked - CEILING_OFF_WALL) / walked;
                    look_up(
                        [
                            start[0] + (end[0] - start[0]) * stop,
                            start[1] + (end[1] - start[1]) * stop,
                            base[2],
                        ],
                        walked - CEILING_OFF_WALL,
                    );
                }
            }
        }
    }
    allowed.max(0.0)
}

/// How far over `base` (units) the camera's place may stand this frame.
/// Where there is no ceiling nearby, it may rise as high as the framing
/// asks. Where there is one, it may rise to `CEILING_MARGIN` under it. The
/// ceiling is looked for over the place, over where it stands without the
/// shoulder and over the base, and over the points round each of them
/// (`CEILING_RINGS`) that a wall does not shut off. A ceiling far from a
/// spot counts for less (`CEILING_SLOPE`). The rise follows what it finds
/// at `RISE_DOWN` and `RISE_UP`, so the camera does not ride the ceiling's
/// unevenness. The search reach covers `most` (the framing's range), so
/// looking level or up does not lower the rise to `CEILING_REACH`. A camera
/// that no ceiling held down last frame takes a higher limit at once, even
/// when the new pitch asks for more than the ceiling allows, so it does not
/// lag a change of pitch. One that a ceiling held down goes back up at
/// `RISE_UP`.
fn ceiling_rise(
    camera: &mut ThirdPerson,
    (base, place, without_shoulder): ([f32; 3], [f32; 3], [f32; 3]),
    most: f32,
    frame_ms: f32,
    trace: &dyn Fn([f32; 3], [f32; 3]) -> [f32; 3],
) -> f32 {
    let wanted = (place[2] - base[2]).max(0.0);
    let reach = most.max(wanted) + CEILING_REACH;
    let moved = |a: [f32; 3], b: [f32; 3]| {
        let apart: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
        sim::math::length(apart)
    };
    let allowed = match camera.searched {
        Some(found)
            if moved(found.base, base) < CEILING_RESEARCH
                && moved(found.place, place) < CEILING_RESEARCH
                && (found.reach - reach).abs() < CEILING_RESEARCH =>
        {
            found.allowed
        }
        _ => {
            let allowed = search_ceiling((base, place, without_shoulder), reach, trace);
            camera.searched = Some(CeilingSearch {
                base,
                place,
                reach,
                allowed,
            });
            allowed
        }
    };
    let seconds = frame_ms.max(0.0) / 1000.0;
    camera.rise = if !camera.started || frame_ms <= 0.0 {
        allowed
    } else if allowed < camera.rise {
        allowed.max(camera.rise - RISE_DOWN * seconds)
    } else if !camera.held {
        allowed
    } else {
        allowed.min(camera.rise + RISE_UP * seconds)
    };
    camera.held = camera.rise < wanted;
    camera.rise
}

/// How far back (a share of `framing.range`, from 1 to `LOCK_RANGE_MOST`)
/// the camera following `at` must stand for the lock point `point` (the
/// game's space, metres) to lie within `keep` of the screen's half height
/// above or below its middle: the least that does, or the most. Measured
/// as `follow_camera` places the camera, before a wall or ceiling moves it.
fn lock_reach(
    at: &cast::Blended,
    framing: &crate::camera_tune::Framing,
    point: [f32; 3],
    keep: f32,
) -> f32 {
    let half = framing.vertical_fov(FOV_DEGREES) / 2.0 * keep;
    let pitch = at.view[0].clamp(-STEEPEST, STEEPEST);
    let (ahead, _, _) = sim::math::angle_vectors([pitch, at.view[1], 0.0]);
    let ahead = Vec3::from_array(ahead);
    let [x, y, z] = at.origin;
    let aim = Vec3::new(x, y, z + at.state.eye_height + framing.height);
    let point = Vec3::from_array(point) / UNIT;
    let down = |v: Vec3| (-v.z).atan2(Vec2::new(v.x, v.y).length()).to_degrees();
    let fits = |reach: f32| {
        let to = point - (aim - ahead * framing.range * reach);
        to.dot(ahead) > 0.0 && (down(to) - pitch).abs() <= half
    };
    const STEPS: u8 = 24;
    (0..=STEPS)
        .map(|i| 1.0 + (LOCK_RANGE_MOST - 1.0) * f32::from(i) / f32::from(STEPS))
        .find(|&reach| fits(reach))
        .unwrap_or(LOCK_RANGE_MOST)
}

/// One frame of JA's third-person camera on the player `at`, `frame_ms`
/// after the last. The camera keeps an aim point a little above the eye
/// and a place backed off behind it along the view; each chases where it
/// should be, closing a share of the distance every 50 ms, the place the
/// more stiffly the steeper the view and the faster it turns. The chase
/// works on the place without the shoulder, from the camera's `location`,
/// which the view looks along. The shown place is that place moved over the
/// shoulder, which eases toward `shoulder` (units, left below 0) over
/// `frame_ms`. It is traced from the aim point on its own and does not feed
/// back into the chase, so a wall beside the camera does not shorten the
/// camera's distance behind the player more each frame. A low ceiling also
/// limits how high the place may rise (`ceiling_rise`), pulling it in along
/// the view up to `PULL_PER_RISE` per unit lost (no nearer than
/// `BOOM_LEAST`) so the camera keeps its pitch without riding along an
/// uneven ceiling or collapsing in low tunnels.
/// `trace` stops a move of the camera's box short of the level. Looking
/// up with room below the aim point traces straight so the camera keeps
/// its pitch against floors. With `quirks` the shoulder is added after the
/// chase and traced on its own (`shoulder_aside`), and the camera keeps
/// JA's own faults: it backs off from the aim point as if no ceiling were
/// in the way (Q-0016), traces straight to its place, and lags sideways as
/// well. Without them, `eased_out` eases the shown place back out after
/// the level pulled it in (`kept_out`), where it otherwise goes back out
/// at once.
fn follow_camera(
    camera: &mut ThirdPerson,
    (at, framing, damps, orbit): (
        &cast::Blended,
        &crate::camera_tune::Framing,
        (f32, f32),
        [f32; 2],
    ),
    shoulder: f32,
    (quirks, sway, eased_out): (bool, bool, bool),
    frame_ms: f32,
    trace: &dyn Fn([f32; 3], [f32; 3]) -> [f32; 3],
) {
    ease_side(camera, shoulder, frame_ms);
    let pitch = (at.view[0] + orbit[1]).clamp(-STEEPEST, STEEPEST);
    let yaw = at.view[1] + orbit[0];
    let (ahead, _, _) = sim::math::angle_vectors([pitch, yaw, at.view[2]]);
    let [x, y, z] = at.origin;
    let focus = [x, y, z + at.state.eye_height];
    let aim = [focus[0], focus[1], focus[2] + framing.height];
    let backed_from = if quirks { aim } else { trace(focus, aim) };
    let (_, right, _) = sim::math::angle_vectors([0.0, yaw, 0.0]);
    let mut free: [f32; 3] = std::array::from_fn(|i| backed_from[i] - framing.range * ahead[i]);
    if !quirks {
        let over = std::array::from_fn(|i| free[i] + camera.side * right[i]);
        let rise = ceiling_rise(
            camera,
            (backed_from, over, free),
            framing.range,
            frame_ms,
            trace,
        );
        let excess = free[2] - backed_from[2] - rise;
        if excess > 0.0 {
            let sine = (-ahead[2]).max(0.01);
            let room = (framing.range - BOOM_LEAST).max(0.0);
            let pull = (excess / sine).min(excess * PULL_PER_RISE).min(room);
            free = std::array::from_fn(|i| free[i] + pull * ahead[i]);
            free[2] = free[2].min(backed_from[2] + rise);
        }
    }
    let side = if quirks { 0.0 } else { camera.side };
    let aside = |spot: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| spot[i] + side * right[i]) };
    let place = aside(free);
    let (aim_damp, place_damp) = damps;
    // From an aim point out to a place: straight, as JA traces it, or when
    // looking up with room below the target so floors pull the camera in
    // along its view instead of flattening the pitch. Level first and then
    // up or down when above the target (Q-0016) or when the target sits
    // flush on a floor or slope, so a ceiling stops the rise but not the
    // way back. Kept no steeper over or under the target than the view
    // goes: where a wall stops the level leg short (a droid up a sloped
    // side), the vertical one would put it straight over the target, its
    // heading lost. Lowered back along that leg, it stays where it was
    // traced.
    let level_then_vertical = |target: [f32; 3], location: [f32; 3]| {
        let level = trace(target, [location[0], location[1], target[2]]);
        let across = ((level[0] - target[0]).powi(2) + (level[1] - target[1]).powi(2)).sqrt();
        let most = across * STEEPEST.to_radians().tan();
        let rise = (location[2] - target[2]).clamp(-most, most);
        trace(level, [level[0], level[1], target[2] + rise])
    };
    let put = |target: [f32; 3], location: [f32; 3]| {
        if quirks {
            return trace(target, location);
        }
        if location[2] < target[2] {
            let under = trace(target, [target[0], target[1], target[2] - CAMERA_BOX]);
            if target[2] - under[2] >= CAMERA_BOX * 0.5 {
                return trace(target, location);
            }
        }
        level_then_vertical(target, location)
    };

    if !camera.started || frame_ms <= 0.0 {
        camera.target = trace(focus, aim);
        camera.location = put(camera.target, free);
        camera.shown = put(camera.target, place);
        if quirks {
            camera.shown = shoulder_aside(camera, trace);
        }
        camera.short = (apart(place, camera.target) - apart(camera.shown, camera.target)).max(0.0);
        camera.last_yaw = yaw;
        camera.last_pitch = pitch;
        camera.started = true;
        return;
    }

    // Without the quirks, and with Camera Sway off, the camera turns with
    // the view at once, in every Camera Follow mode: its place is the
    // view's own offset from a pivot that trails the character, so a turn
    // neither lags nor sways back after it stops. Camera Follow only sets
    // how closely the pivot keeps up with the character as it moves (the
    // place's damp: JA 30%, Tight 65% each 50 ms, Off at once).
    // With Camera Sway on, the place chases the view's as v0.25.0's camera
    // did (below): it trails a turn and swings round after it stops.
    if !quirks && !sway {
        let keep = (1.0 - place_damp).powf(frame_ms / DAMP_INTERVAL_MS);
        let pivot = chase(aim, camera.target, keep);
        camera.target = trace(focus, pivot);
        let offset: [f32; 3] = std::array::from_fn(|i| free[i] - backed_from[i]);
        let wanted: [f32; 3] = std::array::from_fn(|i| camera.target[i] + offset[i]);
        camera.location = put(camera.target, wanted);
        camera.shown = put(camera.target, aside(wanted));
        camera.last_yaw = yaw;
        camera.last_pitch = pitch;
        kept_out(
            camera,
            apart(aside(wanted), camera.target),
            frame_ms,
            eased_out,
        );
        return;
    }

    // A fast turn stiffens the place's chase.
    let mut turned = (yaw - camera.last_yaw).abs();
    if turned > 180.0 {
        turned = (turned - 360.0).abs();
    }
    let rate = turned / frame_ms;
    let stiffness = if rate < 1.0 {
        0.0
    } else if rate > 2.5 {
        0.75
    } else {
        (rate - 1.0) * 0.5
    };
    camera.last_yaw = yaw;
    camera.last_pitch = pitch;

    let intervals = frame_ms / DAMP_INTERVAL_MS;
    let straighten = |d: [f32; 3], ideal: [f32; 3]| {
        if quirks {
            d
        } else {
            onto_line(d, ideal, right)
        }
    };

    let keep = (1.0 - aim_damp).powf(intervals);
    let target = straighten(chase(aim, camera.target, keep), aim);
    camera.target = trace(focus, target);

    let p = pitch.abs() / 115.0;
    let mut damp = (1.0 - place_damp) * p * p + place_damp;
    if stiffness > 0.0 {
        damp += (1.0 - damp) * stiffness;
    }
    let chased = if damp >= 1.0 {
        free
    } else {
        chase(free, camera.location, (1.0 - damp).powf(intervals))
    };
    let wanted = straighten(chased, free);
    camera.location = put(camera.target, wanted);
    camera.shown = if quirks {
        camera.location
    } else {
        put(camera.target, aside(wanted))
    };
    if quirks {
        camera.shown = shoulder_aside(camera, trace);
    }
    if !quirks {
        kept_out(
            camera,
            apart(aside(wanted), camera.target),
            frame_ms,
            eased_out,
        );
    }
}

/// With the quirks, where the shoulder puts the camera: across the line it
/// looks along from `location`, traced from the aim point, as JA's camera
/// does it after its chase.
fn shoulder_aside(
    camera: &ThirdPerson,
    trace: &dyn Fn([f32; 3], [f32; 3]) -> [f32; 3],
) -> [f32; 3] {
    if camera.side == 0.0 {
        return camera.location;
    }
    let (_, right, _) = sim::math::angle_vectors(camera.looking());
    let aside = std::array::from_fn(|i| camera.location[i] + camera.side * right[i]);
    trace(camera.target, aside)
}

/// How fast the shown place eases back out to where the level lets it
/// stand, after the level pulled it in: the time constant of that ease
/// (ms), so it is most of the way back out in three times this.
const KEPT_OUT_MS: f32 = 50.0;

/// The shown place, pulled in by the level at once but let back out only
/// over `KEPT_OUT_MS`. The camera's box can graze a table or a wall's edge
/// on one frame and miss it on the next (a lock-on camera turns a little
/// every frame); without this the camera jumped toward the character for
/// that one frame and back. Only what the level takes off the place's
/// distance from the aim point (`free`, untraced, less where it was traced
/// to) is eased: in the open nothing is, and the camera moves as before.
/// Not `eased`, the place goes back out at once, as v0.25.0's did, and only
/// the level's pull is kept for when the ease starts.
fn kept_out(camera: &mut ThirdPerson, free: f32, frame_ms: f32, eased: bool) {
    let reach = apart(camera.shown, camera.target);
    let short = (free - reach).max(0.0);
    if !eased {
        camera.short = short;
        return;
    }
    let kept = if short >= camera.short {
        short
    } else {
        short + (camera.short - short) * (-frame_ms / KEPT_OUT_MS).exp()
    };
    let wanted = (free - kept).min(reach);
    if reach > 0.0 && wanted < reach {
        let share = wanted.max(0.0) / reach;
        camera.shown = std::array::from_fn(|i| {
            camera.target[i] + (camera.shown[i] - camera.target[i]) * share
        });
    }
    camera.short = kept;
}

/// The distance between two points (units).
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

impl View {
    /// Where the character `id` is drawn this frame (units): blended between
    /// the snapshots either side of the view's time, or, the own character
    /// of a joined player, from its predictions (`cast::blended_for`).
    pub fn drawn_origin(&self, id: SimId) -> Option<[f32; 3]> {
        let own = self.own.at(self.me);
        cast::blended_for(&self.history, id, self.render_ms, own.as_ref()).map(|at| at.origin)
    }

    /// The angles (degrees) of the view the camera was built from this frame:
    /// the watched body's, blended between ticks as `third_person` takes
    /// them.
    pub fn drawn_view(&self) -> Option<[f32; 3]> {
        let own = self.own.at(self.me);
        self.subject(self.render_ms, own.as_ref()).map(|at| at.view)
    }

    /// Follows remote snapshots up to `ms` not followed yet.
    fn follow_remote(&mut self, ms: f64) {
        let own = self.me.filter(|_| self.own.active);
        let followed = self.followed;
        for snapshot in self
            .history
            .iter()
            .filter(|s| followed.is_none_or(|f| s.tick > f) && s.time_ms as f64 <= ms)
        {
            self.followed = Some(snapshot.tick);
            self.cast.follow((snapshot, &self.level), own, None);
        }
    }

    /// Follows own predicted snapshots up to `own_ms` not followed yet,
    /// keeping predicted blade/shot sparks aligned to displayed remote
    /// targets at `self.render_ms`.
    fn follow_own(&mut self, own_ms: f64) {
        let Some(me) = self.me.filter(|_| self.own.active) else {
            return;
        };
        let followed = self.own.followed;
        let lead = own_ms - self.render_ms;
        let own_history = &self.own.history;
        for (at, snapshot) in own_history.iter().enumerate() {
            if followed.is_some_and(|f| snapshot.tick <= f) || snapshot.time_ms as f64 > own_ms {
                continue;
            }
            self.own.followed = Some(snapshot.tick);
            self.cast.follow((snapshot, &self.level), None, Some(me));
            if let Some(before) = at.checked_sub(1) {
                let correction = Vec3::from_array(self.own.correction);
                let fired = shots::shots(&own_history[before], snapshot, &self.level, None);
                self.own
                    .shots
                    .extend(
                        fired
                            .into_iter()
                            .filter(|shot| shot.by == me)
                            .map(|shot| Shot {
                                muzzle: shot.muzzle + correction,
                                ..shot
                            }),
                    );
                self.own.bolts.extend(
                    shots::fired_bolts(snapshot, me)
                        .into_iter()
                        .map(|bolt| (snapshot.tick, bolt)),
                );
                let shown = snapshot.time_ms as f64 - lead;
                let others = (&self.history[..], shown);
                let contacts = own_contacts(
                    (&self.level, self.doors.as_deref()),
                    others,
                    me,
                    (&own_history[before], snapshot),
                    &mut self.own.cut,
                );
                let correction = Vec3::from_array(self.own.correction);
                self.own
                    .contacts
                    .extend(contacts.into_iter().map(|mut contact| {
                        contact.point += correction;
                        contact
                    }));
            }
        }
    }

    /// Drops any heading held while the camera catches up with a turn.
    fn clear_owed(&mut self) {
        self.handed = None;
        self.hold = None;
        self.owed = [0.0; 2];
        self.seen_view = None;
    }

    /// What the camera adds to the view it follows (`view`, pitch and yaw)
    /// and the orbit this frame (`owed`). As the character takes a turn
    /// (`handed`: facing where the camera looks as it moves, or the way it
    /// was moving as it stops), the camera holds the heading it had last
    /// frame (last frame's view, orbit and what it owed then), turned by
    /// the mouse since. It owes the way from the view and the orbit to that
    /// heading, whichever way the view turns to get there, until the view
    /// arrives. What is left after `OWED_MS` (a pitch held at its limit)
    /// eases out as a let-go orbit does.
    fn pay_owed(&mut self, view: [f32; 3], frame_ms: f32) {
        let now = [view[1], view[0]];
        let orbit = self.orbit;
        let (seen, seen_orbit) = self.seen_view.replace((now, orbit)).unwrap_or((now, orbit));
        if let Some(turned) = self.handed.take() {
            let held = std::array::from_fn(|i| seen[i] + seen_orbit[i] + self.owed[i] + turned[i]);
            self.hold = Some((held, 0.0));
        }
        if let Some((held, ms)) = self.hold.as_mut() {
            *ms += frame_ms;
            let over = *ms > OWED_MS;
            self.owed = [
                crate::camera_tune::around(held[0] - now[0] - orbit[0]),
                held[1] - now[1] - orbit[1],
            ];
            if over || self.owed.iter().all(|owed| owed.abs() < OWED_DONE) {
                self.hold = None;
            }
        } else if self.owed != [0.0; 2] {
            let back = (frame_ms / 1000.0 * OWED_RETURN).min(1.0);
            self.owed = self.owed.map(|owed| owed * (1.0 - back));
        }
        if self.hold.is_none() && self.owed.iter().all(|owed| owed.abs() < OWED_DONE) {
            self.owed = [0.0; 2];
        }
    }

    /// Moves the third-person camera along with the watched player as the
    /// view shows them (`follow_camera`), kept out of the level and its
    /// doors by the camera's box. Nothing happens with no one to watch.
    fn third_person(&mut self, ms: f64, frame_ms: f32) {
        let own = self.own.at(self.me);
        let Some(mut at) = self.subject(ms, own.as_ref()) else {
            return;
        };
        // Under `ground_nav` a player's body turns apart from the player's
        // camera heading (`sim::ground_nav::turn_body_toward`). The camera
        // follows the heading, so a Force Leap, a mod's nav move or a turn
        // to face a target does not swing it. For every other body the
        // heading and the body's facing are the same.
        if self.ground_nav() && self.own_remote().is_none() {
            at.view = sim::motion::view_of(at.state.command_angles, at.state.view_offset);
        }
        self.pay_owed(at.view, frame_ms);
        let walls = (&self.level, self.doors.as_deref());
        let trace = |from, to| stop_short(walls, from, to);
        // The steady glide (Camera Glide Steady, and Off without its glides;
        // Camera Glide Quick frames by its own glide, below): a weapon readied
        // in the watched hand (drawn for a fight, not only carried), or the
        // fists raised, glides the camera from the default camera to the
        // weapon's framing: the guns' for a gun, the melee camera's for
        // anything else. Once the weapon is put away the
        // camera glides back to the default camera (`GLIDE_MS`, eased in
        // and out: smootherstep). A lightsaber is the exception on the way
        // back: the camera starts back as its put-away animation starts
        // and takes as long as the animation does (`glide_with_put_away`).
        // A swap from one weapon to another (the weapon change in
        // progress, or a lightsaber's put-away while the weapons stay out)
        // keeps the camera on the weapon's side, and glides it straight
        // from the melee camera's framing to the guns' or back. The camera
        // keeps following as damped throughout: no change of damping to
        // snap at either end.
        let fighter = at.fighter.as_ref();
        let changing = fighter.is_some_and(|f| f.saber.change != sim::combat::saber::Change::None);
        let readied = self.watched.filter(|id| self.cast.readied(*id));
        // A grenade readied counts as a weapon out: the character faces
        // where the camera looks and the crosshair shows to throw by.
        let grenade = fighter.is_some_and(|f| f.pack.readied == sim::combat::items::Readied::On);
        // A grenade in hand takes a weapon's camera. Readied over a drawn
        // weapon, it holsters the weapon until the throw is done or the
        // grenade is put away (`Pack::redraw`), and the camera keeps that
        // weapon's framing, melee or guns, meanwhile: it neither glides back
        // to the default camera nor follows the put-away. Readied with the
        // weapons away, it takes the melee camera. After the throw the
        // camera keeps that framing while the throw plays out
        // (`GRENADE_THROW_MS`), and while the weapon comes out again
        // (`GRENADE_KEEP_MS` at most; a weapon the holster key kept away lets
        // it go). A weapon readied meanwhile has the framing anyway. The
        // throw itself can count a lightsaber as readied for a frame before
        // it is out again, so that frame does not end the keeping.
        let grenade_redraw = fighter.is_some_and(|f| f.pack.redraw);
        let grenade_out = grenade || grenade_redraw;
        let coming_back = fighter.is_some_and(|f| !f.weapon_away(ms as u64));
        self.grenade_kept_ms = if grenade_out {
            Some(0.0)
        } else {
            self.grenade_kept_ms
                .map(|kept| kept + frame_ms)
                .filter(|kept| *kept < GRENADE_THROW_MS || coming_back && *kept < GRENADE_KEEP_MS)
        };
        let grenade_out = grenade_out || self.grenade_kept_ms.is_some();
        let holstered_grenade = grenade_out && readied.is_none() && !grenade_redraw && !coming_back;
        // An item in use (a medpac, a stim, `Pack::busy`) lowers the weapon
        // for the use, but changes no camera: the one in use stays, and so
        // does standing or facing forward. So does a clip that hides the
        // weapons while it plays (`acting::hides_items`: Security on a lock,
        // setting, disarming or recovering a mine). After the use the
        // weapon's camera stays until the weapon counts as readied again
        // (`ITEM_KEEP_MS` at most), so the frame between them does not jump
        // the camera.
        let using = fighter.is_some_and(|f| {
            f.pack.busy()
                || f.pack.queued.is_some()
                || f.acting
                    .is_some_and(|acting| crate::acting::hides_items(&acting, ms))
        });
        self.item_kept_ms = match (using && self.was_armed, readied.is_some()) {
            (true, _) => Some(0.0),
            (false, true) => None,
            (false, false) => self
                .item_kept_ms
                .map(|kept| kept + frame_ms)
                .filter(|kept| *kept < ITEM_KEEP_MS),
        };
        let armed = readied.is_some() || changing || grenade_out || self.item_kept_ms.is_some();
        self.was_armed = armed;
        self.holstered = !armed && !grenade;
        let holstering = fighter
            .filter(|f| !changing && !grenade_out && f.weapon_away(ms as u64))
            .and_then(saber_putting_away);
        // Which weapon's framing: it follows the weapon in hand while one
        // is readied, keeps the last one's while the camera glides back,
        // and takes the next one's at once from the default camera. A
        // grenade from the default camera takes the melee camera's.
        if let Some(id) = readied {
            let gun = self.cast.gun_readied(id);
            self.camera.gun = if self.camera.armed <= 0.0 {
                f32::from(u8::from(gun))
            } else {
                glide(self.camera.gun, gun, frame_ms)
            };
        } else if holstered_grenade {
            self.camera.gun = if self.camera.armed <= 0.0 || self.tune.glide == Glide::Off {
                0.0
            } else {
                glide(self.camera.gun, false, frame_ms)
            };
        }
        // What the crosshair goes by (`Hands`): a grenade readied, else the
        // weapons away (a Force power used so goes by them too, and the wait
        // after throwing a grenade readied with the weapons away), else a
        // Force power under way, else the weapon whose camera this is. An
        // item in use keeps the weapon's camera, and so the weapon's
        // crosshair, and with the weapons away it keeps none.
        let gun = readied.map_or(self.camera.gun >= 0.5, |id| self.cast.gun_readied(id));
        // The camera in use, for its Always Face Forward and starting view:
        // the weapon's while one counts as readied (an item in use or a
        // swap keeps it), else the default camera's. A grenade readied with
        // the weapons away takes the melee camera's framing but keeps the
        // default camera's view and facing. The character's sheet says
        // whether the weapon is a gun, as the models it holds load some
        // frames after a level change.
        self.grenade = grenade;
        self.casting = fighter.is_some_and(|f| own_cast(f, ms as u64));
        // A shot of the wrist launcher hides the weapon for a moment. Its
        // camera stays in use meanwhile, until the weapon counts as readied
        // again (`ITEM_KEEP_MS` at most).
        let launching = readied.is_none()
            && fighter.is_some_and(|f| {
                !f.weapon_away(ms as u64)
                    && crate::acting::launched_ms(f, ms)
                        .is_some_and(|over| over < f64::from(ITEM_KEEP_MS))
            });
        self.kind = camera_in_use(
            self.kind,
            armed && !holstered_grenade || launching,
            readied.map(|id| self.wields_gun(id)),
        );
        self.kind_known = self.watched.is_some_and(|id| self.cast.steered(id));
        self.hands = if grenade {
            Hands::Grenade
        } else if !armed || holstered_grenade {
            Hands::Away
        } else if fighter.is_some_and(|f| casting(f, ms as u64)) {
            Hands::Force
        } else if gun && fighter.is_some_and(|f| f.shooting.aiming || f.shooting.aim > 0) {
            Hands::BlasterAds
        } else if gun {
            Hands::Blaster
        } else {
            Hands::Melee
        };
        // Every weapon put away (the weapons away, no swap) takes the camera
        // back over a single-bladed lightsaber's put-away time
        // (`saber_put_away_ms`), not `GLIDE_MS`: a gun, a vibroblade, a
        // stun baton and the fists. So do a double-bladed lightsaber and a
        // pair of lightsabers: their put-away animations are longer, but
        // the camera starts back as they start and takes the single-bladed
        // lightsaber's time. A single-bladed lightsaber follows its own
        // animation (`glide_with_put_away`).
        let two_blades = fighter.is_some_and(|f| {
            use sim::combat::saber::Style;
            matches!(f.saber.style, Some(Style::Dual | Style::Staff))
        });
        let single_put_away = || saber_put_away_ms(&self.level);
        self.camera.armed = match holstering {
            Some(_) if two_blades => {
                glide_over(self.camera.armed, false, frame_ms, single_put_away())
            }
            Some(left_ms) => glide_with_put_away(self.camera.armed, left_ms, frame_ms),
            None if !armed => glide_over(self.camera.armed, false, frame_ms, single_put_away()),
            None => glide(self.camera.armed, true, frame_ms),
        };
        // With Camera Glide off the camera jumps to where each glide would
        // end, at the moment it would start: a lightsaber's put-away moves
        // it back to the default camera as the animation starts.
        if self.tune.glide == Glide::Off {
            let out = armed && holstering.is_none();
            self.camera.armed = f32::from(u8::from(out));
            if let Some(id) = readied {
                self.camera.gun = f32::from(u8::from(self.cast.gun_readied(id)));
            }
        }
        // With Camera Glide Quick, at v0.25.0's speeds, only a weapon readied
        // whose camera has its own settings takes the camera there
        // (`GLIDE_IN_MS`), and the camera glides back (`GLIDE_OUT_MS`) as soon
        // as it is put away. While the steady glide counts a weapon as out
        // (`armed`) with none readied, the camera stays where it is, or
        // finishes the glide under way: for a swap between two weapons, and a
        // weapon only tucked away for a grenade, an item in use, Security on a
        // lock or a mine. v0.25.0 glided back for those, and out again after
        // them. The weapon's framing follows that weapon alone, so a weapon
        // whose camera is the default one leaves the glide back as it was. The
        // steady glide above still runs for the crosshair (`Hands`) and the
        // character's facing. A grenade readied with the weapons already away
        // is none of these: a glide back under way goes on under it.
        let tucked = readied.is_none() && (armed && !holstered_grenade || launching);
        let own_camera = readied.map(|id| self.cast.gun_readied(id)).filter(|&gun| {
            if gun {
                self.tune.gun.is_some()
            } else {
                self.tune.melee.is_some()
            }
        });
        let [into, toward_gun] = &mut self.camera.glide_on;
        if let Some(gun) = own_camera {
            *toward_gun = if *into <= 0.0 {
                f32::from(u8::from(gun))
            } else {
                glide_in_out(*toward_gun, gun, frame_ms)
            };
        }
        if !tucked {
            self.camera.glide_into = own_camera.is_some();
        }
        *into = glide_in_out(*into, self.camera.glide_into, frame_ms);
        let blends = self.camera.blends(self.tune.glide);
        // Looking through the own eyes, a gun special narrows the view as
        // [Aim] does, since it raises the gun as [Aim] does
        // (`aim_pose::lift`).
        let special = (self.camera_mode == CameraMode::First)
            .then(|| self.watched.and_then(|id| self.cast.figure(id)))
            .flatten()
            .map_or(0.0, |figure| figure.special_raise(ms));
        let mut framing = watched_framing(&self.tune, blends, at.fighter.as_ref(), special);
        // Locked on, the camera's aim point is lower (`LOCK_HEIGHT`), easing
        // there over `LOCK_FRAMING_MS` and back as the lock goes: an enemy
        // close by, or off to the side over the shoulder, is looked at less
        // steeply from above.
        let step = frame_ms / LOCK_FRAMING_MS;
        self.lock_framing = if self.locked {
            (self.lock_framing + step).min(1.0)
        } else {
            (self.lock_framing - step).max(0.0)
        };
        let eased = crate::target_view::eased(self.lock_framing);
        framing.height *= 1.0 + (LOCK_HEIGHT - 1.0) * eased;
        // It stands further back only as far as it must to keep the enemy on
        // the screen (`lock_reach`), moving there at a steady pace.
        let wanted = match self.lock_point.filter(|_| self.locked) {
            // Out as far as `LOCK_KEEP` needs; back in no nearer than
            // `LOCK_KEEP_IN` allows.
            Some(point) => {
                let out = lock_reach(&at, &framing, point, LOCK_KEEP);
                let back_in = lock_reach(&at, &framing, point, LOCK_KEEP_IN);
                self.lock_reach.clamp(out, back_in.max(out))
            }
            None => 1.0,
        };
        let most = (LOCK_RANGE_MOST - 1.0) * step;
        self.lock_reach += (wanted - self.lock_reach).clamp(-most, most);
        framing.range *= self.lock_reach;
        let damps = self.tune.tracking.damps();
        self.camera.framing = framing;
        // The swap key puts the shoulder on the other side.
        let shoulder = if self.swapped {
            -framing.shoulder
        } else {
            framing.shoulder
        };
        let mut orbit = [self.orbit[0] + self.owed[0], self.orbit[1] + self.owed[1]];
        // Free of the character (Always Face Forward off for the camera in
        // use), the camera keeps its own heading, which only the mouse and the right
        // stick turn: the character turning under it as it runs (each of an
        // analog stick's small changes of way) never moves it.
        let looked = std::mem::take(&mut self.looked);
        if self.loose && self.lock_yaw.is_none() && !self.recentring {
            let heading = self.free_heading.map_or(at.view[1] + orbit[0], |heading| {
                crate::camera_tune::around(heading + looked)
            });
            self.free_heading = Some(heading);
            orbit[0] = crate::camera_tune::around(heading - at.view[1]);
            let settled = self.handed.is_none() && self.hold.is_none() && self.owed == [0.0; 2];
            self.free_orbit = settled.then_some(orbit[0]);
        } else {
            self.free_heading = None;
            self.free_orbit = None;
        }
        // Locked on, the camera looks along the lock's own yaw, measured
        // from the view it follows this frame, so it turns as smoothly as
        // the frames come, not as the view's steps do.
        if let Some(yaw) = self.lock_yaw {
            orbit[0] = sim::combat::mind::turn(yaw, at.view[1]);
        }
        // A turn onto an object stepped to: straight to where it should be
        // (`snap_camera`).
        let frame_ms = if self.snap_camera { 0.0 } else { frame_ms };
        // The camera eases back out after the level pulls it in with Camera
        // Sway off, and while locked on, whose camera turns a little every
        // frame (`kept_out`). With Camera Sway on, as v0.25.0's camera did,
        // it goes back out at once.
        let eased_out = !self.tune.sway || self.locked;
        follow_camera(
            &mut self.camera,
            (&at, &framing, damps, orbit),
            shoulder,
            (self.cast.rig.quirks, self.tune.sway, eased_out),
            frame_ms,
            &trace,
        );
    }

    /// Whether the newest snapshot moves characters by `ground_nav`
    /// (`sim::ActiveSimModes::ground_nav`).
    fn ground_nav(&self) -> bool {
        let Some(newest) = self.history.last() else {
            return false;
        };
        let specs = self.level.sim_mode_specs();
        sim::ActiveSimModes::new(newest.active_sim_modes.clone(), &specs).ground_nav()
    }

    /// The seat's remote droid: from its own predictions while they come
    /// (on the own timeline), else from the host's snapshots.
    fn own_remote(&self) -> Option<sim::remote::Remote> {
        let seat = self.cast.seat;
        let predicted = self
            .own
            .active
            .then(|| cast::remote_in(&self.own.history, seat, self.own.render_ms));
        predicted
            .flatten()
            .or_else(|| cast::remote_in(&self.history, seat, self.render_ms))
    }

    /// Whether the weapons `id` wields, by its sheet, count a gun.
    fn wields_gun(&self, id: SimId) -> bool {
        self.history
            .last()
            .and_then(|newest| {
                let objects = Instances::in_snapshot(&self.level, newest);
                let sheet = cast::sheet_opt(cast::entity(newest, id)?, &objects)?;
                Some(
                    sheet
                        .weapons
                        .iter()
                        .flatten()
                        .any(|weapon| matches!(weapon.delivery, sim::combat::Delivery::Blaster(_))),
                )
            })
            .unwrap_or_else(|| self.cast.gun_readied(id))
    }

    /// Whom the camera follows at `ms`: the seat's remote droid while it
    /// flies one (no party member to drive, the world not held), else the
    /// watched body.
    fn subject(&self, ms: f64, own: Option<&cast::Own<'_>>) -> Option<cast::Blended> {
        self.own_remote()
            .map(|remote| cast::remote_body(&remote))
            .or_else(|| {
                self.watched
                    .and_then(|id| cast::blended_for(&self.history, id, ms, own))
            })
    }

    /// One step of the remote view to `ms`, `frame_ms` after the last.
    fn advance_remote(&mut self, ms: f64, frame_ms: f32) {
        self.follow_remote(ms);
        let own_drives_me = self.own.active && self.me.is_some();
        let me = self.me;
        self.cast
            .steer_filtered(&self.history, ms, frame_ms, &self.close, None, |id| {
                !own_drives_me || Some(id) != me
            });
        for (id, keyed) in self
            .cast
            .keyframed_filtered(ms, |id| !own_drives_me || Some(id) != me)
        {
            if let Some(at) = cast::blended(&self.history, id, ms) {
                let at = Vec3::from_array(at.origin);
                self.keyed.push((keyed, (id, at, ms as f32)));
            }
        }
        let own_camera =
            self.own.active && (self.watched == self.me || self.own_remote().is_some());
        if !self.fixed && !own_camera {
            self.third_person(ms, frame_ms);
        }
    }

    /// One step of the local player's own predicted timeline to `own_ms`.
    fn advance_own(&mut self, own_ms: f64, frame_ms: f32) {
        self.follow_own(own_ms);
        if let Some(own) = self.own.at(self.me) {
            let me = own.id;
            self.cast.steer_filtered(
                &self.history,
                own_ms,
                frame_ms,
                &self.close,
                Some(&own),
                |id| id == me,
            );
            for (id, keyed) in self.cast.keyframed_filtered(own_ms, |id| id == me) {
                if let Some(at) = cast::blended_for(&self.history, id, own_ms, Some(&own)) {
                    let at = Vec3::from_array(at.origin);
                    self.keyed.push((keyed, (id, at, own_ms as f32)));
                }
            }
        }
        let own_camera = self.watched == self.me || self.own_remote().is_some();
        if !self.fixed && own_camera {
            self.third_person(self.render_ms, frame_ms);
        }
    }

    /// Whether a `camera` command or walk mode holds the camera (`fixed`).
    pub(crate) fn is_fixed(&self) -> bool {
        self.fixed
    }

    /// Starts over in a new world, in a new scene or the same one: the
    /// characters, the snapshots, the camera. `redressed` are the seats dressed
    /// again whose new bodies are not hung yet. Blades' indices returned to
    /// retire.
    fn reset(
        &mut self,
        swap: &SceneSwap,
        scenes: Option<&ActiveScenes>,
        redressed: &mut Vec<crate::wardrobe::Redress>,
        commands: &mut Commands,
    ) -> Vec<usize> {
        let was = std::mem::replace(&mut self.generation, swap.generation);
        // The frames before were of another place, however near the camera
        // stands to where it stood.
        commands.insert_resource(crate::temporal::TemporalCut(true));
        let kept = !swap.scene || self.elsewhere.stays(scenes);
        let mut retired = self.cast.reset(kept, commands);
        let departed = std::mem::take(&mut self.departed);
        if swap.scene {
            // Those still gone when the player comes back are hidden anew.
            for root in departed.into_values().flatten() {
                commands.entity(root).try_insert(Visibility::Inherited);
            }
            let (old, new) = (std::mem::take(redressed).into_iter())
                .partition(|redress: &crate::wardrobe::Redress| redress.generation == was);
            let mut scene = InScene {
                cast: self.cast.leave(),
                models: Vec::new(),
                retired: std::mem::take(&mut retired),
                redressed: old,
            };
            self.elsewhere.turn(&mut scene, scenes);
            self.cast.enter(scene.cast, swap.body.as_deref());
            retired = scene.retired;
            *redressed = new;
            let generation = swap.generation;
            redressed.extend((scene.redressed.into_iter()).map(|redress| {
                crate::wardrobe::Redress {
                    generation,
                    ..redress
                }
            }));
        }
        self.level = swap.level.clone();
        self.history.clear();
        self.followed = None;
        self.started = false;
        // In walk mode the camera starts behind the player again in a new
        // module (`walk::step`), where it stood in the last one otherwise.
        if crate::walk::on() {
            self.fixed = false;
        }
        // The shoulder stays where it was: a new module does not slide it in.
        self.camera = ThirdPerson {
            side: self.camera.side,
            armed: self.camera.armed,
            gun: self.camera.gun,
            glide_on: self.camera.glide_on,
            glide_into: self.camera.glide_into,
            ..ThirdPerson::default()
        };
        // A glide between the views was of the last place too: it ends in the
        // view it was headed for. The new place's camera comes into use anew
        // (`view_keys`), cutting to the view it starts in.
        if matches!(self.camera_mode, CameraMode::Third | CameraMode::First) {
            self.camera_mode = if heads_first(self) {
                CameraMode::First
            } else {
                CameraMode::Third
            };
        }
        self.view_glide = None;
        self.entered = None;
        self.kind = crate::camera_tune::Kind::Default;
        self.kind_known = false;
        self.grenade = false;
        self.casting = false;
        self.last_shot = None;
        self.view_offset = None;
        self.first.restart();
        self.me = None;
        self.watched = None;
        self.watching = None;
        self.close.clear();
        self.own = OwnTimeline::default();
        self.clear_owed();
        self.grenade_kept_ms = None;
        self.item_kept_ms = None;
        self.was_armed = false;
        self.holstered = true;
        // The free camera's world heading was of the last place: in the new
        // one it starts again from where the character faces, so a character
        // that arrives facing another way is not shown from the front.
        self.loose = false;
        self.free_heading = None;
        self.looked = 0.0;
        self.free_orbit = None;
        retired
    }

    /// Takes a joined player's new predictions (a rewind's replace the
    /// ticks they repeat) and updates the own monotonic clock's target.
    fn take_own(&mut self, own: &OwnView) {
        self.own.active = true;
        let parts = |snapshot: &Snapshot, me: SimId| {
            let p = cast::entity(snapshot, me)?.player?;
            Some((p.legs.anim, p.legs.flip, p.torso.anim, p.torso.flip))
        };
        let name = |(legs, _, torso, _): (motion::Anim, bool, motion::Anim, bool)| {
            format!("{} / {}", legs.name(), torso.name())
        };
        // What the ticks already shown played, before the new predictions
        // replace them: only those a new one repeats (a rewind's).
        let followed = self.own.followed.unwrap_or(0);
        let history = &self.own.history;
        let shown: BTreeMap<u64, _> = self
            .me
            .map(|me| {
                own.fresh
                    .iter()
                    .filter(|fresh| fresh.tick <= followed)
                    .filter_map(|fresh| {
                        let at = history
                            .binary_search_by_key(&fresh.tick, |held| held.tick)
                            .ok()?;
                        Some((fresh.tick, parts(&history[at], me)?))
                    })
                    .collect()
            })
            .unwrap_or_else(BTreeMap::new);
        for snapshot in &own.fresh {
            if let (Some(was), Some(is)) = (
                shown.get(&snapshot.tick),
                self.me.and_then(|me| parts(snapshot, me)),
            ) && *was != is
            {
                self.own.rewrites += 1;
                self.own
                    .rewritten
                    .push_back((snapshot.time_ms, name(*was), name(is)));
                if self.own.rewritten.len() > REWRITES_KEPT {
                    self.own.rewritten.pop_front();
                }
            }
            let keep = self
                .own
                .history
                .partition_point(|held| held.tick < snapshot.tick);
            self.own.history.truncate(keep);
            self.own.history.push(snapshot.clone());
        }
        self.own.target_ms = crate::sim_host::view_ms(&own.presented);
        if !self.own.started
            && let Some(first) = self.own.history.first().map(|s| s.time_ms as f64)
        {
            self.own.render_ms = first;
            self.advance_own(first, 0.0);
            self.own.started = true;
        }
        self.own.correction = own.correction;
        let until = self.own.render_ms - 100.0;
        let old = self
            .own
            .history
            .iter()
            .take_while(|s| (s.time_ms as f64) < until)
            .count();
        // The last one before the moment stays: it is blended from.
        self.own.history.drain(..old.saturating_sub(1));
    }
}

/// Whom the camera follows: the seat's standing body (`me`), else
/// (watching: no body, I30 P3, or down, P11) the
/// `follow`th living party member in id order, round: the host's first.
/// The seat watches whenever this is not `me`.
pub(crate) fn camera_subject(
    snapshot: &Snapshot,
    me: Option<SimId>,
    follow: usize,
) -> Option<SimId> {
    me.or_else(|| {
        let party: Vec<SimId> = snapshot
            .entities
            .iter()
            .filter(|entity| {
                snapshot.in_party(entity) && entity.fighter.as_ref().is_some_and(|f| f.alive())
            })
            .map(|entity| entity.id)
            .collect();
        (!party.is_empty()).then(|| party[follow % party.len()])
    })
}

/// A creature's body let go: a module's creature's model hidden, a made
/// one's despawned, its character forgotten with its hitbox and weapons
/// (their blades' indices returned to retire).
fn let_go(
    cast: &mut Cast,
    models: &[Option<(Entity, Vec<Entity>)>],
    leaves: Leaves,
    hitboxes: &mut Hitboxes,
    visibility: &mut Query<&mut Visibility>,
    commands: &mut Commands,
) -> Vec<usize> {
    match leaves {
        Leaves::Placed(body, object) => {
            if let Some(Some((root, _))) = models.get(body)
                && let Ok(mut shown) = visibility.get_mut(*root)
            {
                *shown = Visibility::Hidden;
            }
            let Some((id, blades)) = cast.forget_body((body, object), commands) else {
                return Vec::new();
            };
            hitboxes.0.remove(&id);
            blades
        }
        // Its weapons go first: they hang from its hands, so the body's
        // despawn would take them too, and theirs come after it.
        Leaves::Made(gone) => {
            hitboxes.0.remove(&gone.id);
            let blades = cast.forget((gone.id, Owner::Creature(gone.index)), commands);
            commands.entity(gone.root).despawn();
            blades
        }
    }
}

/// A watching seat's key (`Action::Follow`, N unless rebound) follows the
/// next party member.
fn follow_keys(
    actions: Option<Res<crate::pad::Actions>>,
    screens: Option<Res<crate::ui_view::UiOpen>>,
    mut view: ResMut<View>,
) {
    let Some(actions) = actions else {
        return;
    };
    if view.watched == view.me || screens.is_some_and(|open| open.0) {
        return;
    }
    if actions.pressed(crate::settings::Action::Follow) {
        view.follow = view.follow.wrapping_add(1);
    }
}

/// While Always Face Forward is off for the camera in use, the orbit the
/// movement keys aim by (`camera_tune::Orbit::yaw`) takes how far the
/// camera's own heading really lies from the view (`View::free_orbit`). It
/// does so while the character stands, while a walk to a target moves it with
/// no key held (`Orbit::walking`), and while the power wheel is open or the
/// orbit key is held (`Orbit::settles`).
/// Something may turn the view without the camera turning with it. A walk
/// to a target turns the character toward the target, a script may face
/// the character another way, and the view may snap to where the character
/// stands. Without this, the next push of [Forward] would run the character
/// the way it faces, not the way the camera looks. It would run off
/// sideways on the screen until the key was let go.
pub(crate) fn settle_orbit(orbit: &mut crate::camera_tune::Orbit, free_orbit: Option<f32>) {
    let settles = orbit.standing || orbit.walking || orbit.settles;
    if let Some(yaw) = free_orbit.filter(|_| orbit.may_stand && settles) {
        // `yaw` is from the last frame drawn. The camera turns by the mouse's
        // turn of this frame as well (`View::looked`).
        orbit.yaw = crate::camera_tune::around(yaw - orbit.turned.x);
    }
}

/// The sim turned the character by `turn` (degrees: yaw to the left above 0,
/// pitch down) without being asked to, or undid that much of a turn it was
/// asked for: a saber lock, a grab and some lightsaber moves hold the
/// character's facing. The camera stays put, so the orbit takes the same turn
/// the other way, and the next `camera_tune::steer` asks for the lost turn
/// again until the sim lets the character turn.
/// A running character always turns back to the way the keys point. One that
/// attacks or blocks is asked again only for what the sim undid of its turn to
/// the camera (`camera_tune::Orbit::asked`), as some attacks turn the character
/// themselves.
pub(crate) fn keep_camera(orbit: &mut crate::camera_tune::Orbit, turn: [f32; 2]) {
    if !orbit.may_stand {
        return;
    }
    let lost = if orbit.running {
        Vec2::from_array(turn)
    } else {
        -orbit.undone(-Vec2::from_array(turn))
    };
    if lost == Vec2::ZERO {
        return;
    }
    orbit.yaw = crate::camera_tune::around(orbit.yaw - lost.x);
    orbit.pitch -= lost.y;
    orbit.loose = true;
}

/// Keeps that the player looks through the own eyes, or not (`first`), in
/// camera `kind` (`Settings::keep_view`). While the default camera keeps the
/// current view (`camera_tune::Enter::Keep`), the view now is its too, in
/// whichever camera it changed: the game starts in it
/// (`Settings::first_person`), as it was when the player left.
pub(crate) fn keep_view(
    settings: &mut crate::settings::Settings,
    tune: &crate::camera_tune::CameraTune,
    kind: crate::camera_tune::Kind,
    first: bool,
) {
    use crate::camera_tune::{Enter, Kind};
    settings.keep_view(kind, first);
    if tune.enters(Kind::Default) == Enter::Keep {
        settings.keep_view(Kind::Default, first);
    }
}

/// The camera's orbit taken, and its options while the player's options
/// stand (`View::tuned`, `camera_tune`); the zoom asked for moves the
/// camera's range, past its nearest into the own eyes and back out of
/// them. The view key (`Action::View`, F1 unless rebound) turns between
/// the own eyes and JA's camera. The settings keep the choices.
#[allow(clippy::too_many_arguments)]
fn view_keys(
    actions: Option<Res<crate::pad::Actions>>,
    screens: Option<Res<crate::ui_view::UiOpen>>,
    mut tune: Option<ResMut<crate::camera_tune::CameraTune>>,
    orbit: Option<ResMut<crate::camera_tune::Orbit>>,
    ui: Option<ResMut<crate::ui_view::Ui>>,
    mut settings: Option<ResMut<crate::settings::Settings>>,
    mut view: ResMut<View>,
    lock: Option<Res<crate::hud_api::ActionLockState>>,
    modes: Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
    mut host_rig: Option<ResMut<crate::combat_modes::HostCameraRig>>,
) {
    if let Some(tune) = tune.as_deref().filter(|_| view.tuned) {
        use crate::camera_tune::{Enter, Kind};
        let was = view.tune.enters(Kind::Default);
        view.tune = *tune;
        // No longer set to keep it, it remembers the view it was last in
        // itself, not the one a weapon's camera has been in since.
        if was == Enter::Keep
            && view.tune.enters(Kind::Default) != Enter::Keep
            && !view.view_unsaved
            && let Some(unarmed) = view.unarmed_view
            && let Some(settings) = settings.as_mut()
        {
            settings.keep_view(Kind::Default, unarmed);
        }
        // The default camera set to keep the current view: the view now is
        // the one the game starts in (`keep_view`).
        if was != Enter::Keep
            && view.tune.enters(Kind::Default) == Enter::Keep
            && view.entered.is_some()
            && !view.view_unsaved
            && matches!(view.camera_mode, CameraMode::Third | CameraMode::First)
            && let Some(settings) = settings.as_mut()
        {
            // With a weapon's camera in use, the view kept until now is the
            // default camera's own, for when it is set to remember again.
            if view.entered != Some(Kind::Default) && view.unarmed_view.is_none() {
                view.unarmed_view = settings.kept_view(Kind::Default);
            }
            settings.keep_view(Kind::Default, heads_first(&view));
        }
    }
    let kotor_rig = modes
        .as_deref()
        .is_some_and(|m| m.has(sim::hooks::ModeCaps::KOTOR_RIG));
    let mut orbit = orbit;
    // The camera glides into the own eyes (`ViewGlide`): the character may
    // stand no longer, so it turns to face where the camera looks as a
    // weapon drawn makes it (`camera_tune::steer`), and the glide ends
    // looking where the camera looked, not swung round to where the
    // character faced. A cut into the eyes keeps the facing, as v0.25.0's.
    let gliding_in = view
        .view_glide
        .is_some_and(|glide| glide.toward == Toward::Eyes);
    view.screen_open = screens.is_some_and(|open| open.0);
    let zoom = orbit.as_deref_mut().map_or(0.0, |orbit| {
        orbit.free = view.following;
        orbit.first = view.own_eyes;
        orbit.entering = gliding_in;
        view.orbit_held = orbit.held;
        // The character stands while the camera turns around it only with
        // the player's options standing and the camera in use's Always Face
        // Forward off (the default camera's, the melee camera's or the
        // guns'). Locked on, or under a Classic KOTOR camera rig, the
        // character never enters JA free-orbit stand/run mode: locked on it
        // always faces the enemy. With a grenade readied or a Force power
        // under way it faces where the camera looks meanwhile.
        let locked = lock.as_deref().is_some_and(|lock| lock.on);
        orbit.may_stand = !kotor_rig
            && !gliding_in
            && view.following
            && view.tuned
            && view.tune.stands_free(view.kind, locked);
        orbit.aimed = view.grenade || view.casting;
        orbit.shared_attacks = orbit.piloted
            && (view.history.last()).is_some_and(|newest| {
                let hand = crate::sim_host::InHand::of(newest, &view.level, view.cast.seat);
                !hand.blocks()
            });
        // A turn just handed to the character is not in `free_orbit` until the
        // view has taken it (`third_person`), which on a break is not before
        // play goes on.
        if orbit.hand != Vec2::ZERO || view.handed.is_some() {
            view.free_orbit = None;
        }
        settle_orbit(orbit, view.free_orbit);
        // What the sim adds to the player's look changes only when the sim
        // turns the character or holds its facing.
        let offset = (view.history.last())
            .and_then(|newest| newest.body(view.cast.seat))
            .and_then(|body| {
                let player = body.player?;
                Some((body.id, player.view_offset, player.view[0]))
            });
        if let (Some((was, before, _)), Some((now, after, pitch))) = (view.view_offset, offset)
            && was == now
        {
            let [down, left] = std::array::from_fn(|i| {
                sim::math::short_to_degrees(after[i].wrapping_sub(before[i]))
            });
            // At the limit of its pitch the character cannot look where the
            // camera does, and is not asked to again.
            let down = if pitch.abs() < PITCH_FREE { down } else { 0.0 };
            keep_camera(orbit, [left, down]);
        }
        view.view_offset = offset;
        view.piloted = orbit.piloted;
        view.orbit = [orbit.yaw, orbit.pitch];
        view.locked = locked;
        view.lock_yaw = lock.as_deref().and_then(|lock| lock.camera_yaw);
        view.recentring = lock.as_deref().is_some_and(|lock| lock.recentring);
        view.lock_point = lock.as_deref().and_then(|lock| lock.point);
        // An attack, a block or an aim turns the character to face where the
        // camera looks for as long as it lasts (`camera_tune::Orbit::facing`),
        // and so do a grenade readied and a Force power under way, but for a
        // walk to a target, which turns the character itself:
        // the camera is behind it then, and its crosshair line, the aim
        // assist and the slower turn while aiming are the player's own.
        view.loose = orbit.may_stand && !orbit.facing && (!orbit.aimed || orbit.piloted);
        // A turn just handed to the character: the camera holds its heading
        // until the view it follows has turned there. The mouse's turns
        // meanwhile, of the character or the camera around it, turn the
        // heading held too, so the camera turns with the mouse and nothing
        // else.
        if view.following {
            let turned = [-orbit.turned.x, orbit.turned.y];
            view.looked += turned[0];
            if orbit.hand != Vec2::ZERO || view.handed.is_some() {
                let [yaw, pitch] = view.handed.unwrap_or([0.0; 2]);
                view.handed = Some([yaw + turned[0], pitch + turned[1]]);
            } else if let Some((held, _)) = view.hold.as_mut() {
                *held = [held[0] + turned[0], held[1] + turned[1]];
            }
        }
        view.swapped = orbit.swapped;
        let zoom = orbit.take_zoom();
        if view.tuned { zoom } else { 0.0 }
    });
    let Some(actions) = actions else {
        return;
    };
    if view.screen_open {
        return;
    }
    let mut first = view.camera_mode == CameraMode::First;
    // A camera coming into use (the weapons readied or put away, a melee
    // weapon swapped for a gun, the first frame) starts in its own view
    // (`camera_tune::Enter`): the one it was last in, or always the own eyes,
    // or always the third-person camera. The camera left keeps the view it
    // was in, for its Remember. Only the player's own character with the
    // player's options standing, and not under a Classic KOTOR camera rig.
    let kind = view.kind;
    // Under that rig no camera here is in use. The one in use after it comes
    // into use anew.
    if kotor_rig {
        view.entered = None;
    }
    if view.entered != Some(kind)
        && view.kind_known
        && matches!(view.camera_mode, CameraMode::Third | CameraMode::First)
        && view.tuned
        && !kotor_rig
        && view.me.is_some()
        && view.watched == view.me
        && let Some(settings) = settings.as_mut()
    {
        // A glide under way counts as the view it is headed for.
        let heading = heads_first(&view);
        if let Some(left) = view.entered
            && !view.view_unsaved
        {
            settings.keep_view(left, heading);
        }
        view.unarmed_view = match (view.entered, kind) {
            (_, crate::camera_tune::Kind::Default) => None,
            (Some(crate::camera_tune::Kind::Default), _) => Some(heading),
            // Loaded with a weapon out: the default camera's own view is the
            // one the settings have.
            (None, _) => (view.unarmed_view)
                .or_else(|| settings.kept_view(crate::camera_tune::Kind::Default)),
            _ => view.unarmed_view,
        };
        // A run started with a view of its own (`--camera`) keeps it in its
        // first camera, and the settings keep the player's.
        if !std::mem::take(&mut view.camera_asked) {
            let starts = view
                .tune
                .enters(kind)
                .first_person(settings.kept_view(kind), heading);
            view.view_unsaved &= starts == heading;
            if !view.view_unsaved {
                keep_view(settings, &view.tune, kind, starts);
            }
            // The camera glides to the view it starts in, or cuts
            // (`turn_view`); the first camera of all cuts. A glide already
            // headed there goes on.
            if starts != heading {
                first = if view.entered.is_some() {
                    turn_view(&mut view, starts)
                } else {
                    starts
                };
            }
        }
        view.entered = Some(kind);
    }
    // A glide is in third person until the camera reaches the back of the
    // head on its way in, and in first person until it is clear of the head
    // on its way out (`VIEW_HEAD_CLEAR`). At the head on the way in, the
    // camera waits for the character to take the turn handed to it
    // (`View::pay_owed`, `OWED_MS` at most), then settles onto the eyes as
    // first person places them. Once out of the head, a glide out stays in third person.
    match view.view_glide {
        Some(glide) if glide.toward == Toward::Eyes => {
            // On a break the character does not turn until play goes on, so
            // there is nothing to wait for.
            let paused = (view.history.last()).is_some_and(|last| last.paused_by.is_some());
            let turning = view.handed.is_some() || view.hold.is_some();
            // A glide turned back while the view is still in first person
            // never left it.
            let there = glide.near || view.camera_mode == CameraMode::First;
            first = there && (paused || !turning);
            if first {
                view.view_glide = Some(ViewGlide::new(Toward::Settle));
            }
        }
        Some(glide) if glide.toward == Toward::Out => {
            first = first && glide.near && glide.share < 1.0;
        }
        _ => {}
    }
    // The zoom moves the range of the camera in use (the one the camera is
    // most of the way into): the guns' while one is readied, the melee
    // camera's while a melee weapon or the fists are, else the default
    // camera's. A weapon's camera that uses the default camera's settings
    // zooms the default camera.
    let (armed, gun) = view.camera.blends(view.tune.glide);
    let range = match (armed >= 0.5, gun >= 0.5) {
        (true, true) if view.tune.gun.is_some() => crate::camera_tune::GUN_RANGE_KEY,
        (true, false) if view.tune.melee.is_some() => crate::camera_tune::MELEE_RANGE_KEY,
        _ => crate::camera_tune::RANGE_KEY,
    };
    let mut ranged = None;
    // A glide under way counts as the view it is headed for, as for the
    // View key below: a step of the wheel in while the camera glides into
    // the own eyes does not start the glide again, and a step out turns it
    // back.
    let heading_first = heads_first(&view);
    // The view the player switches to this frame.
    let mut chosen = None;
    match view.camera_mode {
        CameraMode::Third | CameraMode::First if zoom != 0.0 && !heading_first => {
            let now = settings.as_ref().and_then(|settings| settings.value(range));
            match crate::camera_tune::zoomed(now, zoom) {
                Some(share) => ranged = Some(share).filter(|share| Some(share.as_str()) != now),
                None => {
                    first = turn_view(&mut view, true);
                    chosen = Some(true);
                }
            }
        }
        CameraMode::Third | CameraMode::First if zoom < 0.0 && heading_first => {
            // Zoomed out of the own eyes.
            first = turn_view(&mut view, false);
            chosen = Some(false);
            ranged = Some(crate::camera_tune::NEAREST.to_string());
        }
        _ => {}
    }
    if actions.pressed(crate::settings::Action::View) {
        // A glide under way counts as the view it is headed for: the key
        // turns it back.
        if matches!(view.camera_mode, CameraMode::Third | CameraMode::First) {
            let to_first = !chosen.unwrap_or_else(|| heads_first(&view));
            first = turn_view(&mut view, to_first);
            chosen = Some(to_first);
        }
    }
    // The view switched to is kept at once, before a glide has reached it: a
    // load or the end of the game meanwhile does not lose it. Watching
    // another party member, the player's own camera keeps it, not the camera
    // of the weapon that member has out.
    if let (Some(first), Some(settings)) = (chosen, settings.as_mut()) {
        let own = if view.watched == view.me {
            kind
        } else {
            view.entered.unwrap_or(crate::camera_tune::Kind::Default)
        };
        view.view_unsaved = false;
        keep_view(settings, &view.tune, own, first);
        settings.save_views();
    }
    // A glide into the own eyes that starts this frame takes the character's
    // standing at once, as `gliding_in` does from the next frame on. With a
    // wall holding the camera at the head, the glide is over by then, and
    // the turn around the character would be dropped before the character
    // took it (`camera_tune::steer`): the camera would swing round to where
    // the character faces.
    if !gliding_in
        && (view.view_glide).is_some_and(|glide| glide.toward == Toward::Eyes)
        && let Some(orbit) = orbit.as_deref_mut()
    {
        orbit.may_stand = false;
        orbit.entering = true;
        view.loose = false;
    }
    // Kept at once (the view runs after the screens' settings are taken),
    // the camera and the screens' copy brought up to date.
    if let (Some(share), Some(settings)) = (ranged, settings.as_mut()) {
        settings.apply(range, &share);
        view.tune = settings.camera();
        if let Some(tune) = tune.as_mut() {
            **tune = view.tune;
        }
        if let Some(mut ui) = ui {
            settings.shown(&mut ui);
        }
    }
    let mode = match view.camera_mode {
        CameraMode::Third | CameraMode::First if first => CameraMode::First,
        CameraMode::Third | CameraMode::First => CameraMode::Third,
        other => other,
    };
    if mode != view.camera_mode {
        view.camera_mode = mode;
        // Into the own eyes, the turn of a camera free of the character
        // (Always Face Forward off), or of one that glided in, is dropped at
        // once. The orbit drops it only a frame or two later
        // (`camera_tune::Orbit::first`), and the eyes would take it meanwhile
        // as the head's free look: a frame turned aside. A turn made with the
        // orbit key is the head's free look from here on, as in v0.25.0.
        if mode == CameraMode::First
            && let Some(orbit) = orbit.as_deref_mut()
            && (view.view_glide.is_some() || orbit.loose && !orbit.held)
        {
            view.orbit = [0.0; 2];
            view.loose = false;
            orbit.drop_turn();
        }
    }
    if let Some(rig) = host_rig.as_deref_mut() {
        rig.set_first_person(view.camera_mode == CameraMode::First);
    }
}

/// What the view takes over each frame: seats armed again, blades retired,
/// the own shots, creatures made in play, seats dressed again, the dead
/// left lying.
type Handovers<'w> = (
    ResMut<'w, Rearms>,
    ResMut<'w, RetiredBlades>,
    Option<ResMut<'w, OwnFire>>,
    ResMut<'w, Made>,
    ResMut<'w, crate::wardrobe::Wardrobe>,
    ResMut<'w, Fading>,
);

/// Who hangs on whom: each entity's parent and children.
type Family<'w, 's> = (
    Query<'w, 's, &'static ChildOf>,
    Query<'w, 's, &'static Children>,
);

/// Real time, the player's screen as scripts set it, the camera shake of
/// the player's own perfect block, and KOTOR's weapon sounds.
type Pace<'w> = (
    Res<'w, Time<Real>>,
    (Option<Res<'w, OwnScreen>>, Option<Res<'w, ClashShake>>),
    Option<Res<'w, WeaponSounds>>,
);

/// Makes the bodies of the characters in hidden scenes, a few in each frame.
/// The frame that shows such a scene is short then.
fn prepare_hidden(
    scenes: Option<Res<ActiveScenes>>,
    swap: Res<SceneSwap>,
    models: Query<(Entity, &SceneModel)>,
    blasters: Option<Res<crate::blaster_view::BlasterView>>,
    mut view: ResMut<View>,
    mut commands: Commands,
) {
    // The frame that shows another scene has enough to do, and so do those after
    // it that make the models of the shots.
    let is_busy = swap.is_changed() || blasters.is_some_and(|blasters| blasters.is_making);
    let Some(scenes) = scenes.filter(|_| !is_busy) else {
        return;
    };
    let is = |state| scenes.iter().any(|(_, entry)| entry.state == state);
    // The entities of a scene come first in the time that a frame has.
    if !is(CellRenderState::ResidentHidden) || is(CellRenderState::PendingSpawn { hidden: true }) {
        return;
    }
    let View {
        cast, elsewhere, ..
    } = &mut *view;
    let mut slice = Slice::new(HardwareBudget::current().spawn_slice());
    for (&cell, entry) in scenes.iter() {
        if entry.state != CellRenderState::ResidentHidden {
            continue;
        }
        let hidden = elsewhere.of(cell);
        let scene = &entry.scene;
        if hidden.models.len() != scene.models.len() {
            hidden.models = cast::model_index(&models, cell, scene.models.len());
        }
        let seats = &entry.bodies;
        while cast.make_ready(
            &mut hidden.cast,
            (scene, seats),
            &hidden.models,
            &mut commands,
        ) {
            slice.end_part();
            if !slice.has_room() {
                return;
            }
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    presented: Res<PresentedSnapshot>,
    (seat, mut own, mut contacts, bolt_hits): (
        Res<OwnSeat>,
        Option<ResMut<OwnView>>,
        Option<ResMut<Contacts>>,
        Option<Res<crate::bolt_hits::BoltHits>>,
    ),
    (mut rearms, mut retired, mut fire, mut made, mut wardrobe, mut fading): Handovers,
    (swap, mut request, primary, origin): (
        Res<SceneSwap>,
        ResMut<CameraRequest>,
        PrimaryScene,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
    (time, (screen, clash), kotor): Pace,
    mut view: ResMut<View>,
    (mut hitboxes, mut guns, (mut roots, mut heights, mut heads), mut eyes, mut own_remote): (
        ResMut<Hitboxes>,
        ResMut<Guns>,
        (ResMut<BodyRoots>, ResMut<BodyHeights>, ResMut<BodyHeads>),
        ResMut<first_person::Eyes>,
        ResMut<OwnRemote>,
    ),
    scene_models: Query<(Entity, &SceneModel), Without<DormantCell>>,
    root: Query<Entity, With<SceneRoot>>,
    (mut transforms, mut visibility, globals, (parents, children)): (
        Query<&mut Transform>,
        Query<&mut Visibility>,
        Query<&GlobalTransform>,
        Family,
    ),
    (
        mut lives,
        (mut sim_blades, mut audit),
        (mut aim, mut camera_aim, mut near, mut taken, mut low_ready),
        watching,
        (
            mut taken_shot,
            photo,
            look_turn,
            stim,
            mod_cam_cmd,
            mut mod_cam_active,
            mod_rig,
            mut host_rig,
        ),
    ): (
        ResMut<LiveBlades>,
        (Option<ResMut<SimBlades>>, Option<ResMut<AuditLog>>),
        (
            ResMut<Aim>,
            ResMut<crate::sim_host::CameraAim>,
            ResMut<crate::camera_tune::OwnNear>,
            ResMut<CameraTaken>,
            Option<ResMut<crate::holster_view::LowReady>>,
        ),
        Option<ResMut<crate::dialogue_view::Watching>>,
        (
            ResMut<ShotTaken>,
            Option<Res<crate::photo_mode::PhotoMode>>,
            Option<Res<crate::target_view::LookTurn>>,
            Option<Res<crate::stim_fx::StimFx>>,
            Option<Res<crate::view_mods::ModCameraCommand>>,
            Option<ResMut<crate::view_mods::ModCameraActive>>,
            Option<Res<crate::view_mods::ModRigCamera>>,
            Option<ResMut<crate::combat_modes::HostCameraRig>>,
        ),
    ),
    mut cameras: Query<(Entity, &mut Projection), SceneCamera>,
    (
        mut facts,
        dump_due,
        mut cues,
        (mut cuts, mut punch, duel_opts),
        mut hooks,
        (mut body_clips, mut staged_models, mut posed_feet, mut clip_step_walkers),
        mut steps,
        doors,
        mut loose,
    ): (
        ResMut<DumpFacts>,
        Res<DumpDue>,
        ResMut<Cues>,
        (
            ResMut<crate::dismemberment::Cuts>,
            ResMut<crate::dismemberment::DismemberPunch>,
            Option<Res<crate::settings::DuelOptions>>,
        ),
        Option<ResMut<crate::script_fx::HookVisuals>>,
        (
            Option<ResMut<crate::scene::BodyClips>>,
            Option<ResMut<crate::scene::StagedModels>>,
            Option<ResMut<crate::ambience::PosedFeet>>,
            Option<ResMut<crate::ambience::ClipStepWalkers>>,
        ),
        ResMut<crate::ambience::ClipSteps>,
        Res<crate::sim_host::PresentedDoors>,
        ResMut<crate::loose_parts::Solving>,
    ),
    mut commands: Commands,
    mut last_scene_rev: Local<u64>,
) {
    let view = &mut *view;
    // A turn onto an object stepped to, and a while after it, puts the
    // camera where it should be each frame, with nothing to ease out.
    view.snap_camera = look_turn.is_some_and(|turn| turn.0.is_some() || turn.1 > 0.0);
    // No ray, nor a camera near the own body, until it is placed this frame.
    aim.0 = None;
    near.0 = None;
    taken.0 = false;
    view.following = false;
    taken_shot.shot = None;
    taken_shot.me = view.me;
    let Some((primary_cell, scene)) = primary.cell().zip(primary.get()) else {
        *camera_aim = crate::sim_host::CameraAim::default();
        return;
    };
    // The photo camera's shot while photo mode is on (`photo_mode`).
    let photo = photo
        .as_deref()
        .and_then(crate::photo_mode::PhotoMode::shot);
    if request.is_changed() && !request.is_added() {
        view.fixed = true;
    }
    // A new world (a module installed, a joined player starting in the
    // host's): the view starts over from the snapshot it arrived in.
    if swap.generation != view.generation {
        let redressed = &mut wardrobe.done;
        let blades = view.reset(&swap, primary.scenes(), redressed, &mut commands);
        retired.0.extend(blades);
        hitboxes.0.clear();
    }
    view.elsewhere.note(primary.scenes());
    fading.starts(swap.generation);
    for lying in fading.left_lying.drain(..) {
        if let Leaves::Made(gone) = lying.leaves {
            commands.entity(gone.root).try_despawn();
        }
    }
    let now_ms = presented.0.current().time_ms;
    let objects = sim::Instances::in_snapshot(&view.level, presented.0.current());
    // A body a dead creature leaves lies on (`going_view`); the rest go now.
    let lies = |view: &View, id: SimId, index: u32| {
        view.cast
            .figure(id)
            .is_some_and(|figure| figure.died().is_some())
            && crate::going_view::lies_on(&view.level, objects.get(index))
    };
    // A new scene, or made creatures' models added to it (`made`).
    let rev = primary.rev();
    let scene_changed = *last_scene_rev != rev;
    *last_scene_rev = rev;
    if scene_changed || view.models.len() != scene.models.len() {
        view.models = cast::model_index(&scene_models, primary_cell, scene.models.len());
    }
    view.cast.seed(scene, &view.models);
    // Made creatures come hold their weapons once drawn; those gone go,
    // with them.
    for arrival in made.here.arrived.drain(..) {
        let at = (arrival.id, Owner::Creature(arrival.index));
        retired
            .0
            .extend(view.cast.arrive(at, arrival.arms, &mut commands));
    }
    let mut leaving: Vec<Leaves> = Vec::new();
    for gone in made.here.left.drain(..) {
        if lies(view, gone.id, gone.index) {
            hitboxes.0.remove(&gone.id);
            fading.lay((gone.id, gone.root), Leaves::Made(gone), now_ms);
        } else {
            leaving.push(Leaves::Made(gone));
        }
    }
    view.doors = doors.of(&presented.0, &swap).map(Cow::into_owned);
    for snapshot in &presented.1 {
        if view.history.last().is_none_or(|s| s.tick < snapshot.tick) {
            if let Some(sim) = sim_blades.as_deref_mut() {
                sim.check(&view.level, snapshot);
            }
            view.history.push(snapshot.clone());
        }
    }
    let Some(newest) = view.history.last() else {
        return;
    };
    view.cast.seat = seat.0;
    let me = cast::me(newest, seat.0);
    // A glide does not fly from one party leader to the next: it ends in the
    // view it was headed for.
    if me != view.me
        && let Some(glide) = view.view_glide.as_mut()
    {
        glide.share = 1.0;
    }
    view.me = me;
    // A downed body is watched from the party like a seat with none (I30
    // P11).
    let standing = newest.standing(seat.0).map(|entity| entity.id);
    view.watched = camera_subject(newest, standing, view.follow);
    view.watching = view.watched.filter(|_| standing.is_none());
    if let Some(mut watching) = watching.filter(|watching| watching.0 != view.watching) {
        watching.0 = view.watching;
    }
    // Characters the armory armed again; any from a scene gone are gone
    // with it.
    for rearm in rearms.0.drain(..) {
        if rearm.generation != swap.generation {
            continue;
        }
        let at = rearm.holder();
        let id = at.1;
        retired
            .0
            .extend(view.cast.rearm(at, &rearm.sheet, rearm.arms, &mut commands));
        if let Some(id) = id.filter(|_| rearm.draws) {
            view.cast.draws(id);
        }
    }
    if let Some(low) = low_ready.as_deref_mut() {
        if let Some(id) = low.cancel_flourish.take() {
            view.cast.cancel_draw(id);
        }
        if let Some(id) = low.flourish.take()
            && view.cast.anim_rig_mode() == crate::odyssey_anim::AnimationRigMode::OdysseyNative
        {
            view.cast.draws(id);
        }
    }
    // Seats dressed again, once their new bodies are spawned; any from a
    // scene gone are gone with it.
    let models = &view.models;
    let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut wardrobe.done)
        .into_iter()
        .filter(|redress| redress.generation == swap.generation)
        .partition(|redress| models.get(redress.body).is_some_and(Option::is_some));
    wardrobe.done = waiting;
    for redress in ready {
        let seat = sim::Seat(redress.seat);
        if let Some((old, _)) = view
            .cast
            .body_of(seat)
            .and_then(|old| view.models.get(old)?.clone())
            && let Ok(mut shown) = visibility.get_mut(old)
        {
            *shown = Visibility::Hidden;
        }
        let ir = &scene.models[redress.body].ir;
        let rig = cast::BodyRig::new(ir, &view.cast.rig, redress.hold)
            .walking(redress.gait)
            .with_acted(redress.acted)
            .wearing(redress.loose)
            .with_head_arc_v(redress.head_arc_v)
            .holding_head(redress.head_rigid);
        let rig = Arc::new(rig);
        let id = newest.own(seat).map(|entity| entity.id);
        retired.0.extend(
            view.cast
                .redress((seat, id), redress.body, rig, &mut commands),
        );
    }
    view.cast.cast(
        newest,
        &view.level,
        scene,
        &view.models,
        &mut hitboxes,
        &mut commands,
    );
    // Each in the body it wears: a disguise's once `made` has it.
    view.cast.disguise(
        (newest, &view.level),
        |id| made.disguise(id),
        scene,
        &view.models,
        (&mut hitboxes, &mut visibility),
        &mut commands,
    );
    // A creature the module placed is drawn while the snapshot has it, in
    // the world or departing: one destroyed (a companion made again from
    // its template, a script's `DestroyObject`) leaves with its weapons, as
    // one made in play does (`made`'s own). Absent from both the newest
    // drawn and the newest presented, so a guest's rebuilt history lagging
    // its remote one does not take a creature away for good.
    let present: BTreeSet<u32> = [newest, presented.0.current()]
        .into_iter()
        .flat_map(|snapshot| snapshot.all_drawn())
        .filter_map(|entity| match entity.kind {
            sim::Kind::Object(ObjectKind::Creature, index) => Some(index),
            _ => None,
        })
        .collect();
    for creature in &scene.creature_views {
        if present.contains(&creature.object)
            || made.makes(creature.object)
            || view.departed.contains_key(&creature.object)
        {
            continue;
        }
        let model = view.models.get(creature.body).and_then(Option::as_ref);
        let root = model.map(|&(root, _)| root);
        view.departed.insert(creature.object, root);
        let leaves = Leaves::Placed(creature.body, creature.object);
        let fallen = view
            .cast
            .fallen_in(creature.body)
            .filter(|id| lies(view, *id, creature.object));
        match (fallen, root) {
            (Some(id), Some(root)) => {
                hitboxes.0.remove(&id);
                fading.lay((id, root), leaves, now_ms);
            }
            _ => leaving.push(leaves),
        }
    }
    leaving.extend(fading.done(now_ms).into_iter().map(|lying| lying.leaves));
    for leaves in leaving {
        let (cast, models) = (&mut view.cast, view.models.as_slice());
        let blades = let_go(
            cast,
            models,
            leaves,
            &mut hitboxes,
            &mut visibility,
            &mut commands,
        );
        retired.0.extend(blades);
    }
    let seat_bodies = view.cast.show_seats(newest, &view.models, &mut visibility);
    guns.0 = view.cast.guns();
    roots.0 = view.cast.roots();
    heights.0 = view.cast.heights();
    heads.0 = view.cast.heads();
    let target = crate::sim_host::view_ms(&presented.0);
    if let Some(own) = own.as_deref() {
        view.take_own(own);
    }
    if !view.started {
        // From the first snapshot on, however far the sim has gone: every
        // run reaches a moment the same way.
        let Some(first) = view.history.first().map(|s| s.time_ms as f64) else {
            return;
        };
        view.render_ms = first;
        view.advance_remote(first, 0.0);
        view.started = true;
    }
    // Who is posed this frame, chosen before the steps: they read their
    // torso's motion as they steer. The camera where it was last frame, in
    // game space (metres), and what it saw.
    let camera = cameras
        .iter()
        .next()
        .and_then(|(entity, projection)| Some((*transforms.get(entity).ok()?, projection)));
    let eye = camera.map_or(Vec3::ZERO, |(t, _)| {
        crate::scene::to_game_world(t.translation, origin.as_deref())
    });
    let sees = camera.map(|(t, projection)| projection.compute_frustum(&GlobalTransform::from(t)));
    let zoom = camera.and_then(|(_, projection)| match projection {
        Projection::Perspective(perspective) => Some(1.0 / (perspective.fov / 2.0).tan()),
        _ => None,
    });
    view.close = view.cast.nearest(
        &view.history,
        target,
        (eye, sees.as_ref(), zoom),
        view.me,
        origin.as_deref(),
    );
    let shown_ms = view.render_ms;
    while view.render_ms + 1e-6 < target {
        let next = (view.render_ms + STEP_MS).min(target);
        let frame = (next - view.render_ms) as f32;
        view.render_ms = next;
        view.advance_remote(next, frame);
    }
    let own_target = view.own.target_ms;
    while view.own.active && view.own.started && view.own.render_ms + 1e-6 < own_target {
        let next = (view.own.render_ms + STEP_MS).min(own_target);
        let frame = (next - view.own.render_ms) as f32;
        view.own.render_ms = next;
        view.advance_own(next, frame);
    }
    own_remote.0 = view.own_remote();
    if let Some(own) = own.as_deref_mut() {
        own.followed = view.own.followed;
    }
    // Each figure's whooshes as its weapon sounds (`weapon_sounds`).
    if let Some(newest) = view.history.last() {
        let objects = Instances::in_snapshot(&view.level, newest);
        for (keyed, at) in view.keyed.drain(..) {
            let kotor = kotor.as_deref().map(|kotor| {
                let entity = cast::entity(newest, at.0);
                (kotor, entity.and_then(|e| kotor.row(e, newest, &objects)))
            });
            cues.0.extend(crate::blade_fx::keyframed(&keyed, at, kotor));
        }
    }
    let found = std::mem::take(&mut view.own.contacts);
    if let Some(contacts) = contacts.as_deref_mut() {
        contacts.0.extend(found);
    }
    if let Some(fire) = fire.as_deref_mut() {
        publish_fire(view, fire);
    }
    // Keep what the moment is blended from, and the blades' last strokes
    // (where a killing one went through, `ragdolls`).
    let ms = view.render_ms;
    let old = view
        .history
        .iter()
        .take_while(|s| (s.time_ms as f64) < ms - crate::ragdolls::KEPT_MS)
        .count();
    // Freed beside the frame: the view often holds a snapshot's last
    // handle, and a whole world's state takes a while to give back.
    let gone: Vec<Arc<Snapshot>> = view.history.drain(..old).collect();
    if !gone.is_empty() {
        bevy::tasks::AsyncComputeTaskPool::get()
            .spawn(async move { drop(gone) })
            .detach();
    }
    let own = view.own.at(view.me);
    // Where the sim's blades are, for the hands that grip them to reach.
    // A body looked through its own eyes holds its held block in one pose,
    // and its hands reach for that pose's blades.
    let drawn: Vec<(SimId, Option<cast::BlockReach>)> = (view.close.iter())
        .map(|&id| {
            let block = view.cast.figure(id).and_then(cast::Figure::block_reach);
            (id, block)
        })
        .collect();
    let reach: cast::Reaching =
        sim_blades::in_hands_of(&view.level, (&view.history, ms), &drawn, own.as_ref());
    // A watching seat (no body of its own, or down) aims at nothing.
    let watching = view.watched != view.me;
    let in_dialogue = talk_shown(view, seat.0).is_some();
    let may_first = view.camera_mode == CameraMode::First
        && !watching
        && !view.fixed
        && photo.is_none()
        && !in_dialogue;
    // The own gun is held up before the eyes the player looks through, as
    // they are planned for this frame before the body is posed
    // (`first_person::FirstPerson::plan`). The camera takes the same eyes
    // once the body is posed. Leaving first person clears the eye before
    // `cast.draw` so no 1-frame first-person pose flashes in 3rd person.
    let planning = if may_first {
        own_planning(view, (shown_ms, ms), own.as_ref(), time.delta_secs())
    } else {
        view.first.show(&mut commands);
        None
    };
    let planned = planning.as_ref().and_then(|planning| {
        let shown = view.first.plan(planning)?;
        // The eye keeps far enough from a wall that the corners of the
        // view's near plane stay out of it (`first_person_box`).
        let from = planning.eye_height / UNIT;
        let eye = stop_short_by(
            (&view.level, view.doors.as_deref()),
            first_person_box(view.first.near()),
            from.to_array(),
            (from + shown / UNIT).to_array(),
        );
        let kept = Vec3::from_array(eye) * UNIT - planning.eye_height;
        view.first.kept(kept);
        Some(kept)
    });
    view.cast.eye = planned;
    // Sync dismemberment settings & own player id for swing-accurate severing.
    view.cast.ragdolls.dismember_mode = duel_opts
        .as_deref()
        .map_or(crate::settings::DismemberMode::Full, |o| o.dismemberment);
    view.cast.ragdolls.own_player = view.me;
    // A script's screen shake turns the camera, and so does the shake of
    // the player's own perfect block (`blade_fx::ClashShake`). A script's
    // shake runs on the world's clock, the perfect block's on the real one,
    // so that the perfect block's slow motion does not stretch it.
    let roll = crate::view_rng::mix32_salted(ms.to_bits() as u32, 0x5ac3);
    let real_s = time.elapsed().as_secs_f64();
    let real_ms = real_s * 1000.0;
    let shake_on = duel_opts.as_deref().is_none_or(|o| o.camera_shake);
    let shakes = [
        (screen.as_ref().and_then(|screen| screen.shake), ms),
        (
            clash.filter(|_| shake_on).and_then(|clash| clash.0),
            real_ms,
        ),
    ];
    let mut shaken = (shakes.into_iter()).fold([0.0; 2], |[pitch, yaw], (shake, now)| {
        let [p, y] = shake.map_or([0.0; 2], |shake| {
            shake.angles(now, [roll & 1 == 1, roll & 2 == 2])
        });
        [pitch + p, yaw + y]
    });
    if shake_on {
        let cam_rot = cameras
            .single()
            .ok()
            .and_then(|(e, _)| globals.get(e).ok())
            .map_or(Quat::IDENTITY, |gt| gt.to_scale_rotation_translation().1);
        let (py, pp) = punch.angles(cam_rot * Vec3::X, cam_rot * Vec3::Y, real_s);
        shaken[0] += pp;
        shaken[1] += py;
    }
    // The own gun held up before the eyes turns with the camera through a
    // shake and the own gun's kick (`camera_turn`), so it keeps its place
    // in the view.
    let own_kick = view
        .me
        .filter(|_| !watching)
        .and_then(|me| own_shooting(view, me));
    view.cast.eye_turn = camera_turn(
        shaken,
        own_kick.as_ref().map(|(shooting, _)| shooting),
        own_kick.map_or(0.0, |(_, ms)| ms),
    );
    // The bolts that struck bodies lately: the bodies flinch from them.
    view.cast.bolt_hits = bolt_hits.map_or_else(Vec::new, |hits| hits.0.clone());
    let posed = view.cast.draw(
        (&view.history, &view.level),
        ms,
        (&view.close, &reach),
        view.me,
        own.as_ref(),
        &mut transforms,
        &mut Props {
            visibility: &mut visibility,
            parents: &parents,
            lives: &mut lives,
            commands: &mut commands,
            root: root.iter().next(),
        },
    );
    // What the bodies play keys their emitters (`own_fx`).
    if let Some(body_clips) = &mut body_clips {
        body_clips.0 = std::mem::take(&mut view.cast.body_clips);
    }
    if let Some(posed_feet) = &mut posed_feet {
        posed_feet.0 = std::mem::take(&mut view.cast.posed_feet);
    }
    if let Some(clip_step_walkers) = &mut clip_step_walkers {
        clip_step_walkers.0 = std::mem::take(&mut view.cast.clip_step_walkers);
    }
    if let Some(staged_models) = &mut staged_models {
        staged_models.0.clear();
    }
    let staged = stage_stunts(
        view,
        ms,
        scene,
        &mut transforms,
        staged_models.as_deref_mut(),
    );
    // The hilts on the belts hang from the bodies as posed, a cutscene's
    // stunts too.
    view.cast
        .hang_hilts(ms, &mut transforms, &globals, root.iter().next());
    // A cutscene's next staged line is a cut, which puts every robe back on
    // its target.
    let line = staged_line(view);
    loose.posed(
        (
            std::mem::take(&mut view.cast.worn),
            &view.history,
            own.as_ref(),
        ),
        line != view.staged,
        camera.map(|_| crate::loose_parts::Seen { eye, sees }),
    );
    view.staged = line;
    // What KOTOR's clips' own events bring as drawn (`clip_events`): the
    // scripts' and rounds' clips, and a cutscene's stunts.
    let mut heard = view.cast.heard();
    heard.extend(staged);
    if !heard.is_empty()
        && let (Some(kotor), Some(newest)) = (kotor.as_deref(), view.history.last())
    {
        let objects = Instances::in_snapshot(&view.level, newest);
        for (id, heard) in heard {
            if heard == crate::clip_events::Heard::Contact {
                hooks.iter_mut().for_each(|hooks| {
                    hooks.0.push(crate::script_fx::HookVisual {
                        row: crate::clip_events::CONTACT_SPARKS,
                        place: crate::script_fx::Place::Hook {
                            on: id,
                            hook: crate::clip_events::SPARKS_HOOK,
                        },
                    })
                });
                continue;
            }
            let (Some(entity), Some(at)) = (
                cast::entity(newest, id),
                cast::blended(&view.history, id, ms),
            ) else {
                continue;
            };
            if heard == crate::clip_events::Heard::Footstep {
                steps.0.push((id, Vec3::from_array(at.origin)));
                continue;
            }
            let row = kotor.in_hand(entity, &objects);
            let at = (id, Vec3::from_array(at.origin), ms as f32);
            cues.0
                .extend(crate::clip_events::cue(heard, at, (kotor, row)));
        }
    }
    // The cuts the deaths drawn just now made: parted this frame, as their
    // limbs first fly (`severing::apply`, after this system).
    cuts.0.append(&mut view.cast.cuts);
    let shown_blades = (sim_blades.is_some() || audit.is_some()).then(|| {
        sim_blades::in_hand(
            &view.cast,
            &view.level,
            (&view.history, ms),
            own.as_ref(),
            &view.close,
        )
    });
    if let Some(sim) = sim_blades.as_deref_mut() {
        sim.ms = ms;
        sim.shown = shown_blades.clone().unwrap_or_else(Vec::new);
    }
    let Some(at) = view.subject(ms, own.as_ref()) else {
        // No one to look through: the own head shown, its flashes whole.
        view.first.show(&mut commands);
        eyes.0 = None;
        return;
    };

    let soles = cast::soles(at.origin);
    taken_shot.soles = soles;
    let camera_soles = side_camera_on_foe(&view.history, ms, (view.me, at.origin)).unwrap_or(soles);
    // The pose is made from where the body is drawn, lowered for its feet
    // (`foot_plant`).
    let drawn_soles = soles - Vec3::Z * view.me.map_or(0.0, |me| view.cast.lowered_by(me));
    if let (Some((file, traced)), Some(posed), Some(rig)) =
        (&mut view.trace, &posed, view.cast.player_rig())
    {
        let correction = Vec3::from_array(view.own.correction).length();
        write_trace(
            file,
            traced,
            rig,
            posed,
            (drawn_soles, ms, correction),
            &at.state,
        );
    }
    if let (Some(audit), Some(posed), Some(rig), Some(id)) = (
        audit.as_deref_mut(),
        &posed,
        view.cast.player_rig(),
        view.me,
    ) {
        let world = posed_world(rig, posed, drawn_soles);
        let drawn: Vec<(&str, Transform)> = anim_audit_log::audited_nodes(&rig.node_names())
            .into_iter()
            .filter_map(|(name, node)| Some((name, *world.get(node)?)))
            .collect();
        audit.begin(
            (&view.cast, &view.history, ms),
            own.as_ref(),
            id,
            &drawn,
            shown_blades.as_deref().unwrap_or(&[]),
        );
    }
    // Knight and Master Speed widen the view (`script_fx::OwnScreen`). The
    // shakes turn it (`shaken`, worked out before the bodies were posed).
    let wide = framed_fov(&view.camera, &view.tune);
    let fov = screen.as_ref().map_or(wide, |screen| screen.fov(wide, ms));
    // A medpac or a stim landing kicks the view out a little and eases it
    // back (`stim_fx`).
    let fov = fov
        + stim
            .as_deref()
            .map_or(0.0, crate::stim_fx::StimFx::fov_kick);
    let talk = (!view.fixed)
        .then(|| {
            talk_camera(
                view,
                seat.0,
                (soles, ms),
                &TalkScene {
                    placed: &scene.cameras,
                    pull_backs: &scene.pull_backs,
                    models: &scene.cutscene_models,
                    drawn: &|node| {
                        globals.get(node).ok().map(|placed| {
                            crate::scene::to_game_world(placed.translation(), origin.as_deref())
                        })
                    },
                },
            )
        })
        .flatten();
    // The own eyes while the player looks through them: its own body, not
    // watching (down or bodiless), no conversation, `camera` command or
    // photo mode holding the view.
    let body = view
        .me
        .filter(|_| view.camera_mode == CameraMode::First && talk.is_none())
        .filter(|_| !watching && !view.fixed && photo.is_none())
        .and_then(|me| view.cast.drawn_body(me)?.kotor);
    view.eyeless = (view.me)
        .and_then(|me| view.cast.drawn_body(me))
        .is_some_and(|body| {
            (body.kotor).is_none_or(|(model, _)| !view.first.has_eyes(model, scene))
        });
    // Free look turns the head alone, away from where the body faces and
    // aims (`camera_tune::Orbit::first`).
    let free_look = view.orbit != [0.0; 2];
    let first_view = host_rig
        .as_deref()
        .and_then(|rig| rig.paused_first_person_view())
        .unwrap_or(at.view);
    let first = body.and_then(|body| {
        let planning = planning.as_ref()?;
        let mut eye_height = at.origin;
        eye_height[2] += at.state.eye_height;
        let angles = if free_look {
            looked_around(first_view, view.orbit)
        } else {
            first_view
        };
        let drawn = first_person::Drawn {
            place: &|entity| first_person::place(entity, &transforms, &parents),
            hung: &|node| first_person::hung(node, &children, &scene_models),
            scene,
        };
        let looking = first_person::Looking {
            body,
            planning,
            // The weapons the body holds are not cut near the eye
            // (`first_person::NEAR_CUT_TAG`).
            weapons: view
                .me
                .map_or_else(Vec::new, |me| view.cast.weapon_roots(me)),
            under: view.me.map_or(0.0, |me| view.cast.drawn_under(me)),
        };
        let (eye, planned) = view.first.eye(&looking, &drawn, &mut commands)?;
        // A planned eye was kept from the walls before the body was posed.
        // On the first frame through the eyes it is kept from them here: the
        // eye keeps far enough from a wall that the corners of the view's
        // near plane stay out of it (`first_person_box`).
        if planned {
            return Some((eye.to_array(), angles));
        }
        let eye = stop_short_by(
            (&view.level, view.doors.as_deref()),
            first_person_box(view.first.near()),
            eye_height,
            (eye / UNIT).to_array(),
        );
        Some((eye.map(|x| x * UNIT), angles))
    });
    if first.is_none() {
        view.first.show(&mut commands);
    }
    view.own_eyes = first.is_some();
    eyes.0 = view.me.filter(|_| first.is_some());
    // Looking through the own eyes with a blade in hand, the view is wider,
    // so more of each swing shows (`first_person::FirstPerson::widening`).
    let third_fov = fov;
    let fov = if first.is_some() {
        fov * view.first.widening()
    } else {
        fov
    };
    // The view looked through, for the blade brought into view on the next
    // frame (`fp_hands::hand_in_view`).
    if first.is_some() {
        let aspect = (cameras.iter())
            .find_map(|(_, projection)| match projection {
                Projection::Perspective(perspective) => Some(perspective.aspect_ratio),
                _ => None,
            })
            .unwrap_or(1.6);
        let tall = (fov / 2.0).to_radians().tan();
        view.cast.eye_view = [tall, tall * aspect];
    }
    // The own gun's kick turns the view with the line its shots leave
    // along (`sim::combat::bloom`).
    let own = view
        .me
        .filter(|_| !watching && talk.is_none())
        .and_then(|me| own_shooting(view, me));
    // The own blaster's crosshair, through this frame's field of view.
    if let Some(fire) = fire.as_deref_mut() {
        let own = view
            .me
            .filter(|_| !watching && talk.is_none())
            .and_then(|me| own_at(view, me));
        // Looking around through the own eyes, the crosshair is gone: the
        // gun still aims where the body faces.
        let looking_around = first.is_some() && free_look;
        fire.reticle_input = own.filter(|_| !looking_around).and_then(|(own, ms)| {
            let ps = own.player?;
            let now_ms = ms.max(0.0) as u64;
            let shooting = own
                .fighter
                .filter(|fighter| fighter.alive() && !fighter.weapon_away(now_ms))?
                .shooting;
            let blaster = match cast::weapon(own, &objects).delivery {
                sim::combat::Delivery::Blaster(blaster) => blaster,
                _ => cast::sheet(own, &objects).hybrid_offhand_blaster()?.1,
            };
            Some(crate::shots::ReticleInput {
                ps,
                shooting,
                blaster,
                now_ms,
                fov,
            })
        });
        fire.reticle = None;
    }
    let shaken = camera_turn(
        shaken,
        own.as_ref().map(|(s, _)| s),
        own.map_or(0.0, |(_, ms)| ms),
    );
    // The third-person camera's nearness to the own eye, for the own body's
    // fade (`camera_tune::fade_near`), while that camera has the view.
    // While the player's options stand (a headless run keeps JA's camera,
    // its body whole).
    let minigame = crate::minigame_view::takes_view(presented.0.current(), seat.0);
    let following = talk.is_none()
        && first.is_none()
        && !view.fixed
        && !watching
        && !minigame
        && photo.is_none()
        && view.camera_mode == CameraMode::Third;
    view.following = following;
    if !following {
        view.clear_owed();
    }
    near.0 = view.me.filter(|_| following && view.tuned).map(|me| {
        let eye = [
            at.origin[0],
            at.origin[1],
            at.origin[2] + at.state.eye_height,
        ];
        let shown = view.camera.shown;
        let apart: [f32; 3] = std::array::from_fn(|i| shown[i] - eye[i]);
        (me, sim::math::dot(apart, apart).sqrt())
    });
    taken.0 = talk.is_some() || view.fixed || watching || minigame || photo.is_some();
    let mod_pose = mod_cam_cmd.as_deref().and_then(|c| c.0);
    let wall_trace = |from_m: [f32; 3], to_m: [f32; 3]| {
        stop_short(
            (&view.level, view.doors.as_deref()),
            from_m.map(|x| x / UNIT),
            to_m.map(|x| x / UNIT),
        )
        .map(|x| x * UNIT)
    };
    // While a combat mode is on, the camera rig places the camera: a view
    // mod's rig shot, else the game's own rig (`combat_modes::HostCameraRig`).
    // It stands at most 12 metres from the character's eyes.
    let eye_m = [
        at.origin[0] * UNIT,
        at.origin[1] * UNIT,
        (at.origin[2] + at.state.eye_height) * UNIT,
    ];
    let head_height_m = (eye_m[2] - soles.z).clamp(0.8, 2.2);
    if let Some(rig) = host_rig.as_deref_mut() {
        rig.sync_first_person(first.is_some(), first_view[1]);
    }
    let host_shot = if first.is_some() {
        None
    } else {
        host_rig
            .as_deref_mut()
            .and_then(|rig| rig.shot(soles.to_array(), head_height_m, at.view[1], fov, wall_trace))
    };
    let rig_shot = mod_rig.as_deref().and_then(|rig| rig.0).or(host_shot);
    view.rigged = rig_shot.is_some()
        || (host_rig.as_deref()).is_some_and(|rig| rig.is_first_person())
        || matches!(
            mod_pose,
            Some(crate::view_mods::ModCameraPose::Override { blend, .. }) if blend > 0.0
        );
    // Where the eyes are for a glide to keep out of: a standing body's, and
    // the posed head's, which a roll, a kneel or a look down takes away from
    // there. In third person they are taken halfway up the head as it was
    // drawn last.
    let posed = first.map(|(eye, _)| eye).or_else(|| {
        view.view_glide?;
        let (head, rise) = view.cast.head(view.me?)?;
        let head = globals.get(head).ok()?;
        let mut eye = crate::scene::to_game_world(head.translation(), origin.as_deref());
        eye.z += rise / 2.0;
        Some(eye.to_array())
    });
    let heads = [eye_m, posed.unwrap_or(eye_m)];
    // A glide into the eyes ends looking where the camera looks: along the
    // view the character has once it has taken the camera's turn.
    let eyes_view = if view.locked {
        first_view
    } else {
        let [yaw, pitch] = std::array::from_fn(|i| view.orbit[i] + view.owed[i]);
        [first_view[0] + pitch, first_view[1] + yaw, first_view[2]]
    };
    // A glide starts from where the camera stood last frame; with no shot
    // taken yet there is nothing to glide from.
    let last_shot = view.last_shot;
    if let Some(glide) = view.view_glide.as_mut()
        && glide.from.is_none()
    {
        glide.from = last_shot;
        // The settle onto the eyes goes on from where the glide in stood
        // last frame, at the speed it had: its first frame is a frame's
        // step in, or the camera would stand still for a frame.
        if glide.toward == Toward::Settle && !view.screen_open {
            glide.share = time.delta_secs() * 1000.0 / glide.over_ms.max(1.0);
        }
        if glide.from.is_none() {
            view.view_glide = None;
        }
    }
    if let Some(glide) = view.view_glide.as_mut() {
        glide.follow(eye_m, eyes_view[1]);
    }
    let (shot, aimed, mod_active) = place_camera(
        view,
        (photo, talk, first, watching),
        (camera_soles, fov, shaken),
        (
            mod_pose,
            time.elapsed_secs(),
            rig_shot,
            eye_m,
            GlideEnds {
                eyes: (eye_m, eyes_view, fov),
                third_fov,
                heads,
            },
        ),
        origin.as_deref(),
        wall_trace,
        &mut transforms,
        &mut cameras,
    );
    if let Some(active) = mod_cam_active.as_deref_mut() {
        active.0 = mod_active;
    }
    taken_shot.shot = shot;
    let in_third = view.camera_mode == CameraMode::Third;
    // A conversation, photo mode, a script's camera, a camera rig, a mod's
    // camera or another player watched takes the view from a glide: it ends
    // at once where it was headed, in first person or third. No glide starts
    // from such a camera's shot either.
    let taken = photo.is_some() || talk.is_some() || view.fixed || watching || view.rigged;
    view.last_shot = shot.filter(|_| !taken);
    if let Some(glide) = view.view_glide.as_mut() {
        if taken {
            glide.share = 1.0;
            glide.near = glide.toward != Toward::Out;
        } else {
            if !view.screen_open {
                glide.share += time.delta_secs() * 1000.0 / glide.over_ms.max(1.0);
            }
            // Whether the camera stood at the head, for the view to turn
            // there.
            glide.near = shot.is_some_and(|shot| at_head(shot.0, &heads));
        }
        // Into the eyes, the camera waits there for the view to turn to
        // first person; out of them, for it to turn to third.
        let done = match glide.toward {
            Toward::Eyes => false,
            Toward::Settle => glide.share >= 1.0,
            Toward::Out => glide.share >= 1.0 && in_third,
        };
        if done {
            view.view_glide = None;
        }
    }
    taken_shot.held_view = first.map(|_| first_view);
    taken_shot.grenade_shown = first.and(view.cast.grenade_shown);
    aim.0 = aimed.filter(|_| !watching);
    aim.1 = view.hands;
    // Walk mode starts where play's own camera first stands, behind the
    // player. From then on the fly camera has it, as a `camera` command
    // would.
    if crate::walk::on() && !view.fixed && view.camera.started {
        let placed = cameras
            .iter()
            .next()
            .and_then(|(entity, _)| transforms.get(entity).ok());
        if let Some(transform) = placed {
            // A `camera` command already waiting puts the camera instead.
            if request.0.is_none() {
                request.0 = Some(crate::walk::pose(transform));
            }
            view.fixed = true;
        }
    }
    // The own character's weapon in hand stays out after a fight until the
    // holster key puts it away, in first and in third person
    // (`sim::holds::KEEP_OUT`). The low ready's bit is the holster key's
    // to set (`holster_view`). While the player looks through the own eyes
    // in first person, a gun raised to the eye fires from the crosshair line
    // (`sim::holds::EYES`), under which the gun is held. Its bolt then flies
    // along the sights.
    camera_aim.1 = own_holds(camera_aim.1, first.is_some());
    // The own commands' crosshair line: the camera's ray off the player's
    // third-person line, while a camera of the player's looks along its
    // view (its eyes', JA's); none for a conversation's or a fixed one. An
    // attack or a Force power turns a character the camera is free of
    // (`View::loose`) to where the camera looks and takes this line in the
    // same command, so the line is worked out from the view the character
    // has once turned, until the turn has arrived (`View::owed`). With the
    // orbit key held nothing turns it, and there is no line.
    let free = view.camera_mode == CameraMode::Third
        && !view.locked
        && !view.tune.faces_forward(view.kind);
    let facing = if free {
        let [yaw, pitch] = std::array::from_fn(|i| view.orbit[i] + view.owed[i]);
        [at.view[0] + pitch, at.view[1] + yaw, at.view[2]]
    } else {
        at.view
    };
    camera_aim.0 = aim
        .0
        .filter(|_| talk.is_none() && !view.fixed && !(view.loose && view.orbit_held))
        .map_or([0; 3], |look| {
            let player = sim::motion::MotionState {
                origin: at.origin,
                view: facing,
                ..at.state
            };
            sim::combat::mind::aim_for(&player, look.from.map(|metres| metres / UNIT))
        });
    view.frames.push_back(time.delta_secs() * 1000.0);
    if view.frames.len() > FRAMES_KEPT {
        view.frames.pop_front();
    }
    let frames = view.frames.len().max(1) as f32;
    let p = at.state;
    if facts.wanted() {
        let framing = view.camera.framing;
        facts.0.insert(
            "camera_frame".into(),
            serde_json::json!({
                "range": framing.range,
                "height": framing.height,
                "shoulder": framing.shoulder,
                "swapped": view.swapped,
                "fov": framing.fov,
                "eye_height": at.state.eye_height,
                "view": at.view,
                "lock_reach": view.lock_reach,
                "camera_at": view.camera.shown,
                "in_use": format!("{:?}", view.kind),
                "entered": view.entered.map(|kind| format!("{kind:?}")),
                "stands_free": view.loose,
                "locked": view.locked,
                "first_person": view.camera_mode == CameraMode::First,
                "view_glide": view.view_glide.map(|glide| (format!("{:?}", glide.toward), glide.share, glide.near)),
            }),
        );
    }
    if facts.wanted() {
        facts.0.insert(
            "play".into(),
            serde_json::json!({
                "render_ms": ms,
                "origin_units": at.origin,
                "velocity": p.velocity,
                "view": at.view,
                "ground": p.ground.is_some(),
                "ducked": p.ducked(),
                "legs": p.legs.anim.name(),
                "torso": p.torso.anim.name(),
                "legs_yaw": view.me.and_then(|me| view.cast.figure(me)?.yaw()),
                "camera_units": view.camera.location,
                "camera_target_units": view.camera.target,
                "camera_looking": view.camera.looking(),
                "camera_owed": view.owed,
                "camera_armed": view.camera.armed,
                "camera_gun": view.camera.gun,
                "camera_was_armed": view.was_armed,
                "camera_holstered": view.holstered,
                "soles_m": soles.to_array(),
                "watching": view.watched != view.me,
                "follows": view.watched.map(|id| id.0),
                "remote_predicted": view.own.active
                    && cast::remote_in(&view.own.history, view.cast.seat, view.own.render_ms)
                        .is_some(),
                "own_rewrites": view.own.rewrites,
                "own_rewritten": view.own.rewritten,
                // The own gun against the point under the crosshair.
                "sight": view.cast.sight.map(|sight| serde_json::json!({
                    "raise": sight.raise,
                    "muzzle_m": sight.muzzle.to_array(),
                    "target_m": sight.target.to_array(),
                    "target_distance_m": sight.muzzle.distance(sight.target),
                    "barrel_off_deg": sight.barrel_off_deg,
                    "head_off_gun_deg": sight.head_off_gun_deg,
                    "head_off_target_deg": sight.head_off_target_deg,
                    "push_back_m": sight.push_back_m,
                    "shoulder_deg": sight.shoulder_deg,
                    "stock_from_shoulder_m": sight.stock_m,
                    "aside_of_middle_m": sight.aside_m,
                    "support_gap_m": sight.support_gap_m,
                    "face_off_target_deg": sight.face_off_target_deg,
                    "face_roll_deg": sight.face_roll_deg,
                    "face_from_seat_m": sight.face_from_seat_m,
                    "jaw_over_seat_m": sight.jaw_over_seat_m,
                })),
            }),
        );
    }
    let (weapons, blades_lit) = view.cast.arms_drawn();
    if facts.wanted() {
        facts.0.insert(
            "characters".into(),
            serde_json::json!({
                "drawn": view.cast.drawn(),
                "seat_bodies_shown": seat_bodies,
                "weapons_shown": weapons,
                "blades_lit": blades_lit,
                "posed": view.cast.posed,
                "pose_ms": view.cast.pose_ms,
                "posed_sum": view.cast.totals.posed,
                "pose_ms_sum": view.cast.totals.ms,
                "pose_frames": view.cast.totals.frames,
                "arms_ms": view.cast.arms_ms,
                "ragdolls": view.cast.ragdolls.counts(),
                "lying": fading.lying(),
                "ragdoll_ms": view.cast.ragdolls.step_ms,
                "falls": dump_due.0.then(|| view.cast.ragdolls.facts()),
                "frame_ms_mean": view.frames.iter().sum::<f32>() / frames,
                "frame_ms_worst": view.frames.iter().copied().fold(0.0, f32::max),
                "frames": view.frames.len(),
                // Only for a dump: one row per character.
                "roster": dump_due.0.then(|| view.cast.roster(&view.history, ms, &view.level)),
            }),
        );
    }
}

/// The camera's turn: the screen's shake, and the own aim's kick
/// (`sim::combat::bloom`) at `own_ms`, so the screen's middle stays on the
/// line the shots leave along. Up is a smaller pitch, in both.
fn camera_turn(
    shaken: [f32; 2],
    own: Option<&sim::combat::specials::Shooting>,
    own_ms: f64,
) -> [f32; 2] {
    let kick = own.map_or([0.0; 2], |shooting| {
        sim::combat::bloom::kick_at(shooting, own_ms.max(0.0) as u64)
    });
    [shaken[0] + kick[0], shaken[1] + kick[1]]
}

/// The own character as the own time shows it, and that time: a joined
/// player's newest prediction by then, else (the host, one alone) the
/// view's own snapshots at the view's time.
fn own_at(view: &View, me: SimId) -> Option<(&sim::EntityState, f64)> {
    let (history, ms) = if view.own.active {
        (&view.own.history, view.own.render_ms)
    } else {
        (&view.history, view.render_ms)
    };
    let shown = history
        .iter()
        .rev()
        .find(|s| s.time_ms as f64 <= ms)
        .or(history.first())?;
    Some((cast::entity(shown, me)?, ms))
}

/// What the eye the player looks through follows this frame, known before
/// the body is posed (`first_person::Planning`): the camera's subject as
/// blended at `ms`, the steps the player took since `shown_ms`, and the
/// frame's `dt` seconds. The free look turns the view the eye leans along.
/// None with no one to look through.
fn own_planning(
    view: &View,
    (shown_ms, ms): (f64, f64),
    own: Option<&cast::Own<'_>>,
    dt: f32,
) -> Option<first_person::Planning> {
    let at = view.subject(ms, own)?;
    let mut eye_height = at.origin;
    eye_height[2] += at.state.eye_height;
    // Keep body facing for the eye lean and weapon anchor so free look turns
    // only the head without dragging held weapons sideways or rotating `slow`.
    let angles = at.view;
    let figure = view.me.and_then(|me| view.cast.figure(me));
    Some(first_person::Planning {
        eye_height: Vec3::from_array(eye_height) * UNIT,
        over_origin: at.state.eye_height * UNIT,
        angles,
        blade: figure.is_some_and(cast::Figure::blade),
        stepped: view.me.map_or(0.0, |me| {
            first_person::stepped(&view.history, me, (shown_ms, ms))
        }),
        dt,
        tumbling: rides_head(&at, ms),
        sighted: figure.map_or(0.0, cast::Figure::sighted),
        gun: figure.is_some_and(cast::Figure::gun),
    })
}

/// Whether the eye the player looks through rides the drawn head all the
/// way (`first_person::Planning::tumbling`) for the body `at`, as blended at
/// `ms` (sim ms). It does when the body rolls, flips or cartwheels
/// (`sim::motion::tumbles`). It also does when the body spins low with a
/// spin attack of two lightsabers, a double-bladed lightsaber or Tavion's
/// style, and when the body kneels to set, disarm or recover a mine or plays
/// another clip that hides its weapons (`acting::hides_items`: an injection
/// and Security on a door or a container too). Otherwise the eye would stay
/// at eye height through a spin attack and a mine, and the player would see
/// the headless body crouched below the view.
fn rides_head(at: &cast::Blended, ms: f64) -> bool {
    use sim::motion::Anim;
    let spins = matches!(
        at.state.torso.anim,
        Anim::BOTH_SPINATTACK6 | Anim::BOTH_SPINATTACK7 | Anim::BOTH_ALORA_SPIN_SLASH
    );
    let kneels = (at.fighter.as_ref())
        .and_then(|fighter| fighter.acting)
        .is_some_and(|acting| crate::acting::hides_items(&acting, ms));
    at.alive && (sim::motion::tumbles(&at.state) || spins || kneels)
}

/// The own character's shooting as the own time shows it, and that time.
fn own_shooting(view: &View, me: SimId) -> Option<(sim::combat::specials::Shooting, f64)> {
    let (own, ms) = own_at(view, me)?;
    Some((own.fighter.as_ref()?.shooting, ms))
}

/// The probes of the camera's kick (`kjk sim probes --only "camera kick"`):
/// it turns with the sim's kick of the own aim, on top of a shake; with no
/// own aim to follow (watching, talking) only the shake turns it.
#[cfg(feature = "probes")]
pub fn kick_probes() -> sim::probe::Checks {
    let shooting = sim::combat::specials::Shooting {
        kick_mdeg: [-1200, 300],
        fired_at: 5000,
        ..Default::default()
    };
    let kicked = camera_turn([0.5, -0.25], Some(&shooting), 5000.0);
    let alone = camera_turn([0.5, -0.25], None, 5000.0);
    let near = |a: [f32; 2], b: [f32; 2]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
    vec![
        (
            "camera_takes_sim_kick",
            sim::probe::check(
                near(kicked, [-0.7, 0.05]),
                format!("{kicked:?} (want [-0.7, 0.05])"),
            ),
        ),
        (
            "camera_without_own_aim",
            sim::probe::check(
                near(alone, [0.5, -0.25]),
                format!("{alone:?} (want the shake)"),
            ),
        ),
        ("gun_turns_with_camera", gun_turns_with_camera()),
    ]
}

/// The gun held before the own eyes turns with the camera's turn
/// (`cast::view_turn`). A view 10° down and 30° to the left, turned by a
/// kick 1.2° up and 0.3° to the left, takes its forward, its right and its
/// up to the turned view's. With no turn it does not turn at all.
#[cfg(feature = "probes")]
fn gun_turns_with_camera() -> Result<String, String> {
    let view = [10.0, 30.0, 0.0];
    let turn = [-1.2, 0.3];
    let turned = cast::view_turn(view, turn);
    let axes = |angles: [f32; 3]| {
        let (forward, right, up) = collision::trig::angle_vectors(angles);
        [forward, right, up].map(Vec3::from_array)
    };
    let (from, to) = (
        axes(view),
        axes([view[0] + turn[0], view[1] + turn[1], 0.0]),
    );
    let off = (0..3)
        .map(|i| (turned * from[i]).distance(to[i]))
        .fold(0.0_f32, f32::max);
    let still = cast::view_turn(view, [0.0; 2]) == Quat::IDENTITY;
    sim::probe::check(
        off < 1e-5 && still,
        format!("the turned view's axes are {off:.2e} off the camera's; no turn keeps it {still}"),
    )
}

/// The probes of the glide between first and third person and of the camera
/// in use (`kjk sim probes --only "camera views"`).
#[cfg(feature = "probes")]
pub fn view_probes() -> sim::probe::Checks {
    vec![
        ("glide_in_stays_out_of_the_head", glide_stays_out()),
        ("glide_out_clears_the_posed_head", glide_clears_posed_head()),
        ("glide_out_goes_round_the_head", glide_goes_round_head()),
        ("glide_turns_past_half_way_round", glide_turns_on()),
        ("camera_in_use", camera_in_use_steps()),
    ]
}

/// The view turned from 0 to 260 degrees during a glide, 10 degrees a frame:
/// the glide's camera turns the same way round all along, never more than 25
/// degrees in a frame, also as the turn passes 180 degrees, and ends looking
/// where the view does.
#[cfg(feature = "probes")]
fn glide_turns_on() -> Result<String, String> {
    let place = [0.0, 0.0, 1.7];
    let mut glide = ViewGlide {
        from: Some((place, [0.0; 3], 70.0)),
        ..ViewGlide::new(Toward::Eyes)
    };
    let (mut last, mut steps) = (0.0_f32, [f32::MAX, f32::MIN]);
    for frame in 1..=26 {
        let yaw = frame as f32 * 10.0;
        glide.share = frame as f32 / 26.0;
        // The view's angles come round at 180 degrees.
        let to = (place, [0.0, angles::wrap_180(yaw), 0.0], 70.0);
        glide.follow(place, to.1[1]);
        let shown = glide.blend((place, [0.0; 3], 70.0), to).1[1];
        steps = [steps[0].min(shown - last), steps[1].max(shown - last)];
        last = shown;
    }
    sim::probe::check(
        steps[0] >= 0.0 && steps[1] < 25.0 && (last - 260.0).abs() < 0.01,
        format!(
            "turned {last:.1} degrees, {:.1} to {:.1} a frame",
            steps[0], steps[1]
        ),
    )
}

/// A glide into the eyes drawn in third person, from 3.2 m behind and from
/// 0.2 m (a wall), at every share of the way: never nearer the eyes than
/// `VIEW_HEAD_CLEAR`, or than where it began. Where it is stopped it counts
/// as at the head, so the view turns on the next frame. Farther out, the
/// place is left as it is.
#[cfg(feature = "probes")]
fn glide_stays_out() -> Result<String, String> {
    let eye = [1.0, 2.0, 1.7];
    let far = [1.0, 5.2, 1.7];
    let wall = [1.0, 2.2, 1.7];
    let apart = |place: [f32; 3]| Vec3::from_array(place).distance(Vec3::from_array(eye));
    let mut nearest = f32::MAX;
    let mut unturned = 0;
    for step in 0..=20 {
        let mut glide = ViewGlide::new(Toward::Eyes);
        glide.share = step as f32 / 20.0;
        let at = |from: [f32; 3]| {
            let (place, ..) = glide.blend((from, [0.0; 3], 80.0), (eye, [0.0; 3], 80.0));
            (place, short_of_head(place, from, eye))
        };
        let (place, kept) = at(far);
        nearest = nearest.min(apart(kept));
        let stopped = apart(place) < VIEW_HEAD_CLEAR;
        unturned += u32::from(stopped != at_head(kept, &[eye]) || !stopped && kept != place);
        unturned += u32::from(at(wall).1 != wall || !at_head(wall, &[eye]));
    }
    sim::probe::check(
        nearest >= VIEW_HEAD_CLEAR - 1e-3 && unturned == 0,
        format!("nearest {nearest:.3} m from the eyes; {unturned} places wrong"),
    )
}

/// A glide out of the eyes of a kneeling or leaning head, 0.5 m from where a
/// standing body's eyes are, is at the head both where it starts and where
/// the standing eyes are, and is clear of it 0.4 m beyond the
/// standing eyes, which is 0.9 m from the posed ones. A long frame
/// that would take it 1 m out in first person leaves it 0.3 m out, clear of
/// the head, so the view turns on the next frame.
#[cfg(feature = "probes")]
fn glide_clears_posed_head() -> Result<String, String> {
    let (standing, posed) = ([0.0, 0.0, 1.7], [0.5, 0.0, 1.7]);
    let at = [posed, standing, [-0.4, 0.0, 1.7]].map(|place| at_head(place, &[standing, posed]));
    let kept = kept_at_head([-1.0, 0.0, 1.7], &[standing, posed]);
    let out = Vec3::from_array(kept).distance(Vec3::from_array(standing));
    sim::probe::check(
        at == [true, true, false]
            && (out - VIEW_HEAD_CLEAR).abs() < 0.01
            && !at_head(kept, &[standing, posed])
            && kept_at_head(posed, &[standing, posed]) == posed,
        format!(
            "at the head at the posed eyes, the standing eyes and clear of both: {at:?}; \
             a long frame stands {out:.3} m out"
        ),
    )
}

/// A glide from one side of the head to a third-person camera on the other
/// side never stands within 0.3 m of the eyes and ends where that camera is.
/// It also ends there when a wall holds the camera 0.2 m from the eyes.
#[cfg(feature = "probes")]
fn glide_goes_round_head() -> Result<String, String> {
    let (eye, from) = ([0.0, 0.0, 1.7], [-0.5, 0.0, 1.7]);
    let walk = |to: [f32; 3]| {
        let places: Vec<[f32; 3]> = (0..=50)
            .map(|step| {
                let share = step as f32 / 50.0;
                let place = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * share);
                clear_of_head(place, from, to, eye)
            })
            .collect();
        let nearest = (places.iter())
            .map(|place| Vec3::from_array(*place).distance(Vec3::from_array(eye)))
            .fold(f32::MAX, f32::min);
        let end = places.last().copied().unwrap_or(from);
        let missed = Vec3::from_array(end).distance(Vec3::from_array(to));
        (nearest, missed)
    };
    let (open, walled) = (walk([2.0, 0.1, 1.9]), walk([0.2, 0.0, 1.7]));
    sim::probe::check(
        open.0 >= VIEW_HEAD_CLEAR && open.1 < 1e-3 && walled.0 >= 0.199 && walled.1 < 1e-3,
        format!("(nearest to the eyes, off the end) in the open {open:?}, by a wall {walled:?}"),
    )
}

/// The camera in use through a knockdown with the weapons away, a saber
/// drawn, a swap to a blaster, a medpac and the weapons put away.
#[cfg(feature = "probes")]
fn camera_in_use_steps() -> Result<String, String> {
    use crate::camera_tune::Kind;
    let steps = [
        (true, None, Kind::Default),
        (true, Some(false), Kind::Melee),
        (true, None, Kind::Melee),
        (true, Some(true), Kind::Guns),
        (true, None, Kind::Guns),
        (false, None, Kind::Default),
    ];
    let mut kind = Kind::Default;
    let seen = steps.map(|(out, gun, _)| {
        kind = camera_in_use(kind, out, gun);
        kind
    });
    sim::probe::check(
        seen == steps.map(|(.., want)| want),
        format!("the cameras in use: {seen:?}"),
    )
}

/// The probes of the over-the-shoulder camera under an uneven ceiling
/// (`kjk sim probes --only "shoulder camera"`). The camera looks down and
/// the player walks along under a ceiling that steps down and up, and the
/// camera it shows must not jump from one frame to the next, nor leave the
/// level's ceiling. Under no ceiling it stands where the framing puts it.
#[cfg(feature = "probes")]
pub fn shoulder_probes() -> sim::probe::Checks {
    vec![
        ("shoulder_camera_under_ceiling", shoulder_under_ceiling()),
        ("shoulder_camera_in_the_open", shoulder_in_the_open()),
        (
            "shoulder_camera_leaving_a_ceiling",
            shoulder_leaving_ceiling(),
        ),
        ("shoulder_camera_beside_a_wall", shoulder_beside_wall()),
        (
            "shoulder_camera_pitch_in_the_open",
            shoulder_pitch_in_the_open(),
        ),
        (
            "shoulder_ceiling_search_ignores_walls_behind",
            ceiling_search_ignores_walls_and_slopes_behind(),
        ),
        ("shoulder_camera_grazing_kept_out", grazing_kept_out()),
        ("camera_sway", camera_sway()),
        (
            "shoulder_camera_pitch_under_ceiling",
            shoulder_pitch_under_ceiling(),
        ),
        ("camera_pitch_follows_view", camera_pitch_follows_view()),
        ("camera_low_tunnel", camera_low_tunnel()),
        (
            "shoulder_camera_under_ceiling_long_range",
            shoulder_under_ceiling_long_range(),
        ),
        (
            "camera_over_floor_looking_up",
            camera_over_floor_looking_up(),
        ),
        (
            "camera_looking_fallback_at_target",
            looking_fallback_at_target(),
        ),
    ]
}

/// A trace that grazes the level on every other frame (the camera pulled
/// 15 units in, then free) at 60 frames a second. Eased (Camera Sway off,
/// the default, or locked on), the shown camera is pulled in at once and stays in, never
/// more than a third of the 15 units out of the pulled place, instead of
/// jumping 15 units out and back each frame (`kept_out`). Once the level
/// lets go for good it is back out within 0.25 seconds. Not eased (Camera
/// Sway on), it goes the whole 15 units back out on each free frame, as
/// v0.25.0's camera did.
#[cfg(feature = "probes")]
fn grazing_kept_out() -> Result<String, String> {
    let (eased_out, back_ms) = grazed(true);
    let (plain_out, _) = grazed(false);
    sim::probe::check(
        eased_out <= 5.0 && back_ms <= 250.0 && plain_out >= 14.9,
        format!(
            "grazing eased, at most {eased_out:.1} units out of the pulled place, and let go, back out in {back_ms:.0} ms; not eased, {plain_out:.1} units out"
        ),
    )
}

/// The grazing of `grazing_kept_out`, `eased` or not: the most the shown
/// camera stood out of the pulled place (units), and how long it took to
/// go back out once the level let go for good (ms).
#[cfg(feature = "probes")]
fn grazed(eased: bool) -> (f32, f32) {
    let mut camera = ThirdPerson::default();
    let free = 100.0;
    let mut most_out: f32 = 0.0;
    for frame in 0..60 {
        let traced = if frame % 2 == 0 { 85.0 } else { free };
        camera.shown = [traced, 0.0, 0.0];
        kept_out(&mut camera, free, 16.7, eased);
        if frame > 0 {
            most_out = most_out.max(camera.shown[0] - 85.0);
        }
    }
    let mut free_for = 0;
    while camera.shown[0] < free - 0.5 && free_for < 60 {
        camera.shown = [free, 0.0, 0.0];
        kept_out(&mut camera, free, 16.7, eased);
        free_for += 1;
    }
    (most_out, free_for as f32 * 16.7)
}

/// One frame of the shoulder walk (ms), as a 60 Hz view takes it.
#[cfg(feature = "probes")]
const SHOULDER_FRAME_MS: f32 = 16.0;

/// How far (units) the player walks in a frame of the shoulder walk.
#[cfg(feature = "probes")]
const SHOULDER_STRIDE: f32 = 2.0;

/// The most (units) the shown camera may move up or down in one frame of
/// the shoulder walk.
#[cfg(feature = "probes")]
const SHOULDER_JUMP_MOST: f32 = 1.0;

/// How the shoulder probes' camera follows (`follow_camera`): without the
/// quirks, with Camera Sway off and so easing out of the level, as the
/// default options set it.
#[cfg(feature = "probes")]
const PROBED_FOLLOW: (bool, bool, bool) = (false, false, true);

/// The framing of the "shoulder" preset, which the reporter of
/// https://github.com/kjk-engine/kjk/issues/868 used.
#[cfg(feature = "probes")]
const SHOULDER_FRAMING: crate::camera_tune::Framing = crate::camera_tune::Framing {
    range: 73.0,
    height: 10.0,
    shoulder: 22.4,
    fov: 80.0,
};

/// Where the first ceiling patch starts, and how long each is (metres).
#[cfg(feature = "probes")]
const CEILING_START: f32 = -3.0;
#[cfg(feature = "probes")]
const CEILING_PATCH: f32 = 1.5;

/// A level of the probes made of `world`, with the stand-in animations.
#[cfg(feature = "probes")]
fn probe_level(
    name: &str,
    world: impl collision::CollisionWorld + Send + Sync + 'static,
) -> sim::Level {
    sim::Level::new(
        name,
        std::sync::Arc::new(world),
        std::sync::Arc::new(sim::motion::AnimTable::stand_in()),
    )
}

/// A level with a floor and a ceiling made of patches 1.5 m long along x,
/// alternately `high` and `low` (metres) over the floor, wide enough that
/// the ceiling over the camera depends on x alone. With no ceiling it is
/// the floor alone.
#[cfg(feature = "probes")]
fn ceiling_level(ceiling: Option<(f32, f32)>) -> sim::Level {
    use collision::{BoxWorld, Solid};
    let mut world = BoxWorld::floor(60.0, 0.0, 1.0);
    if let Some((high, low)) = ceiling {
        for i in 0..80 {
            let under = if i % 2 == 0 { high } else { low };
            let x = CEILING_PATCH * i as f32 + CEILING_START;
            world = world.with(Solid::level(
                [x, -30.0, under],
                [x + CEILING_PATCH, 30.0, under + 1.0],
            ));
        }
    }
    probe_level("ceiling", world)
}

/// The height of the walking player's aim point (units).
#[cfg(feature = "probes")]
fn shoulder_aim() -> Result<f32, String> {
    let (at, _) = arena_body()?;
    Ok(at.state.eye_height + SHOULDER_FRAMING.height)
}

/// The shown camera at each frame of the shoulder walk on `level`: the
/// player looks down 55°, stands a second, and walks 4 s along x.
#[cfg(feature = "probes")]
fn shoulder_walk(level: &sim::Level) -> Result<Vec<[f32; 3]>, String> {
    let (mut at, _) = arena_body()?;
    let walls = (level, None);
    let trace = |from, to| stop_short(walls, from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    at.origin = [0.0; 3];
    at.view = [55.0, 0.0, 0.0];
    let mut camera = ThirdPerson::default();
    let mut shown = Vec::new();
    let stand = (1000.0 / SHOULDER_FRAME_MS) as u32;
    let walk = (4000.0 / SHOULDER_FRAME_MS) as u32;
    for step in 0..stand + walk {
        if step >= stand {
            at.origin[0] += SHOULDER_STRIDE;
        }
        follow_camera(
            &mut camera,
            (&at, &SHOULDER_FRAMING, damps, [0.0; 2]),
            SHOULDER_FRAMING.shoulder,
            PROBED_FOLLOW,
            SHOULDER_FRAME_MS,
            &trace,
        );
        shown.push(camera.shown);
    }
    Ok(shown)
}

/// Patches alternately 90 and 30 units over the player's aim point: the
/// camera, which wants to stand 60 units over it, has to come down 30 units
/// every time the walk goes under a low patch. The height of the camera it
/// shows moves at most `SHOULDER_JUMP_MOST` in any frame, and it never
/// stands higher than the ceiling over it allows.
#[cfg(feature = "probes")]
fn shoulder_under_ceiling() -> Result<String, String> {
    let aim = shoulder_aim()?;
    let patch = |over: f32| (aim + over) * UNIT;
    let level = ceiling_level(Some((patch(90.0), patch(30.0))));
    let shown = shoulder_walk(&level)?;
    let jumps: Vec<f32> = shown
        .windows(2)
        .map(|w| (w[1][2] - w[0][2]).abs())
        .collect();
    let most = jumps.iter().copied().fold(0.0, f32::max);
    let over = jumps
        .iter()
        .filter(|&&jump| jump > SHOULDER_JUMP_MOST)
        .count();
    let (low, high) = shown.iter().fold((f32::MAX, f32::MIN), |(low, high), p| {
        (low.min(p[2]), high.max(p[2]))
    });
    let ceiling_over = |x: f32| {
        let i = ((x * UNIT - CEILING_START) / CEILING_PATCH).floor() as i32;
        if i % 2 == 0 { aim + 90.0 } else { aim + 30.0 }
    };
    let inside = shown
        .iter()
        .filter(|p| p[2] + CAMERA_BOX > ceiling_over(p[0]) + 0.01)
        .count();
    sim::probe::check(
        most <= SHOULDER_JUMP_MOST && inside == 0,
        format!(
            "over {} frames the shown camera stands {low:.1} to {high:.1} units up, the largest frame moves it {most:.2} units (at most {SHOULDER_JUMP_MOST}), {over} frames move it more, and {inside} frames have it in the ceiling",
            shown.len()
        ),
    )
}

/// With no ceiling, the camera stands where the framing puts it: the aim
/// point's height plus the range times the sine of the 55° pitch, a second
/// into the walk and at its end.
#[cfg(feature = "probes")]
fn shoulder_in_the_open() -> Result<String, String> {
    let shown = shoulder_walk(&ceiling_level(None))?;
    let aim = shoulder_aim()?;
    let wanted = aim + SHOULDER_FRAMING.range * 55f32.to_radians().sin();
    let worst = shown
        .iter()
        .map(|p| (p[2] - wanted).abs())
        .fold(0.0, f32::max);
    sim::probe::check(
        worst < 0.01,
        format!("the camera stands {wanted:.2} units up, at most {worst:.3} off"),
    )
}

/// A level with a floor and one low ceiling, `low` metres over the floor,
/// that ends 3 m along x: past it the room is open.
#[cfg(feature = "probes")]
fn ceiling_edge_level(low: f32) -> sim::Level {
    use collision::{BoxWorld, Solid};
    let world = BoxWorld::floor(60.0, 0.0, 1.0)
        .with(Solid::level([-60.0, -30.0, low], [3.0, 30.0, low + 1.0]));
    probe_level("ceiling edge", world)
}

/// The player walks out from under a ceiling 30 units over the aim point
/// into an open room. The camera has to come up the way it comes up after
/// any low ceiling: the largest frame moves the shown camera at most
/// `SHOULDER_JUMP_MOST` units up, and it takes at least five frames to
/// reach the height the framing asks for.
#[cfg(feature = "probes")]
fn shoulder_leaving_ceiling() -> Result<String, String> {
    let aim = shoulder_aim()?;
    let shown = shoulder_walk(&ceiling_edge_level((aim + 30.0) * UNIT))?;
    let climbs: Vec<f32> = shown.windows(2).map(|w| w[1][2] - w[0][2]).collect();
    let most = climbs.iter().copied().fold(0.0, f32::max);
    let moving = climbs.iter().filter(|&&climb| climb > 0.05).count();
    sim::probe::check(
        most <= SHOULDER_JUMP_MOST && moving >= 5,
        format!(
            "leaving the ceiling, the largest frame moves the camera {most:.2} units up (at most {SHOULDER_JUMP_MOST}) and it climbs over {moving} frames (at least 5)"
        ),
    )
}

/// How far (units) the shown camera moves after a turn has stopped, on an
/// open floor with Camera Follow on Tight at 60 Hz: once settled, the view
/// turns 90 degrees in one frame and holds. The first number is the whole
/// way it moves over the next second, the second the way it moves in that
/// second's last frame. `sway` is Camera Sway, which eases the camera out
/// of the level while off, as the game does.
#[cfg(feature = "probes")]
fn sway_lag(sway: bool) -> Result<(f32, f32), String> {
    use collision::BoxWorld;
    let (mut at, _) = arena_body()?;
    at.origin = [0.0; 3];
    at.view = [0.0; 3];
    let level = probe_level("open floor", BoxWorld::floor(60.0, 0.0, 1.0));
    let trace = |from, to| stop_short((&level, None), from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    let mut camera = ThirdPerson::default();
    let frame = |at: &cast::Blended, camera: &mut ThirdPerson| {
        follow_camera(
            camera,
            (at, &SHOULDER_FRAMING, damps, [0.0; 2]),
            SHOULDER_FRAMING.shoulder,
            (false, sway, !sway),
            SHOULDER_FRAME_MS,
            &trace,
        );
        camera.shown
    };
    for _ in 0..60 {
        frame(&at, &mut camera);
    }
    at.view[1] = 90.0;
    let mut was = frame(&at, &mut camera);
    let (mut moved, mut last) = (0.0, 0.0);
    for _ in 0..60 {
        let now = frame(&at, &mut camera);
        last = apart(now, was);
        moved += last;
        was = now;
    }
    Ok((moved, last))
}

/// Camera Sway off (the default): once a sharp turn of the view stops, the
/// camera stops with it (it moves under 0.01 units in the second after).
/// On: it goes on moving after the turn (more than 1 unit over that
/// second), as v0.25.0's camera did, and settles (under 0.01 units in the
/// second's last frame).
#[cfg(feature = "probes")]
fn camera_sway() -> Result<String, String> {
    let (off_moved, off_last) = sway_lag(false)?;
    let (on_moved, on_last) = sway_lag(true)?;
    sim::probe::check(
        off_moved < 0.01 && on_moved > 1.0 && on_last < 0.01,
        format!(
            "after the turn, sway off moves {off_moved:.3} units (last frame {off_last:.4}); on {on_moved:.3} (last frame {on_last:.4})"
        ),
    )
}

/// The shown camera's distance behind the player (units) after `seconds`
/// of standing 10 units from a wall on the camera's side, with the view
/// level and the camera on the "Ja" tracking, one frame every `frame_ms`.
/// The first number is the distance on the very first frame, which does
/// not chase anything.
#[cfg(feature = "probes")]
fn behind_beside_wall(frame_ms: f32, seconds: f32) -> Result<(f32, f32), String> {
    use collision::{BoxWorld, Solid};
    let (mut at, _) = arena_body()?;
    at.origin = [0.0; 3];
    at.view = [0.0; 3];
    let (ahead, right, _) = sim::math::angle_vectors(at.view);
    let apart = 10.0 * UNIT;
    let wall = |sign: f32| {
        let near = apart * sign;
        let (low, high) = if sign > 0.0 {
            (near, near + 0.01)
        } else {
            (near - 0.01, near)
        };
        Solid::level([-30.0, low, 0.0], [30.0, high, 10.0])
    };
    let level = probe_level(
        "side wall",
        BoxWorld::floor(60.0, 0.0, 1.0).with(wall(right[1].signum())),
    );
    let trace = |from, to| stop_short((&level, None), from, to);
    let damps = crate::camera_tune::Tracking::Ja.damps();
    let mut camera = ThirdPerson {
        side: SHOULDER_FRAMING.shoulder,
        ..ThirdPerson::default()
    };
    let behind = |camera: &ThirdPerson| {
        let from_player: [f32; 3] = std::array::from_fn(|i| at.origin[i] / UNIT - camera.shown[i]);
        (0..2).map(|i| from_player[i] * ahead[i]).sum::<f32>()
    };
    let mut first = 0.0;
    for step in 0..(seconds * 1000.0 / frame_ms) as u32 {
        follow_camera(
            &mut camera,
            (&at, &SHOULDER_FRAMING, damps, [0.0; 2]),
            SHOULDER_FRAMING.shoulder,
            PROBED_FOLLOW,
            frame_ms,
            &trace,
        );
        if step == 0 {
            first = behind(&camera);
        }
    }
    Ok((first, behind(&camera)))
}

/// Standing 10 units from a wall on the shoulder's side, the camera backs
/// off as far as the wall lets it and stays there. After three seconds it
/// stands as far behind the player as on the first frame, at 60 Hz and at
/// 120 Hz.
#[cfg(feature = "probes")]
fn shoulder_beside_wall() -> Result<String, String> {
    let (first, at_60) = behind_beside_wall(1000.0 / 60.0, 3.0)?;
    let (_, at_120) = behind_beside_wall(1000.0 / 120.0, 3.0)?;
    let off = (at_60 - first).abs().max((at_120 - first).abs());
    sim::probe::check(
        off < 0.5,
        format!(
            "beside the wall the camera stands {first:.1} units behind the player on the first frame, {at_60:.1} after 3 s at 60 Hz and {at_120:.1} at 120 Hz (at most 0.5 off)"
        ),
    )
}

/// With no ceiling anywhere, the player looks level for a second and then
/// down 60° in a single frame. The camera's rise reaches the height the
/// new pitch asks for on that frame, so it does not lag the pitch.
#[cfg(feature = "probes")]
fn shoulder_pitch_in_the_open() -> Result<String, String> {
    let (mut at, _) = arena_body()?;
    let level = ceiling_level(None);
    let trace = |from, to| stop_short((&level, None), from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    at.origin = [0.0; 3];
    at.view = [0.0; 3];
    let mut camera = ThirdPerson::default();
    let mut frame = |at: &cast::Blended| {
        follow_camera(
            &mut camera,
            (at, &SHOULDER_FRAMING, damps, [0.0; 2]),
            SHOULDER_FRAMING.shoulder,
            PROBED_FOLLOW,
            SHOULDER_FRAME_MS,
            &trace,
        );
        (camera.rise, camera.held)
    };
    for _ in 0..(1000.0 / SHOULDER_FRAME_MS) as u32 {
        frame(&at);
    }
    at.view = [60.0, 0.0, 0.0];
    let (rise, held) = frame(&at);
    let wanted = SHOULDER_FRAMING.range * 60f32.to_radians().sin();
    sim::probe::check(
        rise >= wanted - 0.01 && !held,
        format!(
            "a frame after the pitch goes to 60° the camera may rise {rise:.1} units, and the framing asks for {wanted:.1}"
        ),
    )
}

/// The ceiling `search_ceiling` finds from the player's aim point, in a
/// level with no ceiling over the player. The camera would stand one range
/// behind the player. In the first level a wall stands behind the player,
/// with a low ceiling in the room beyond it. In the second a slope rises
/// behind the player. Both are thin shells, as the level's collision is.
/// The ideal place lies beyond the wall and under the slope, where the
/// search would read the room's ceiling or the underside of the slope.
/// Neither may count as a ceiling over the player.
#[cfg(feature = "probes")]
fn ceiling_search_ignores_walls_and_slopes_behind() -> Result<String, String> {
    use collision::{BoxWorld, Brush, BrushWorld, Solid};
    let aim = shoulder_aim()?;
    let base = [0.0, 0.0, aim];
    let place = [-SHOULDER_FRAMING.range, 0.0, aim];
    let reach = SHOULDER_FRAMING.range + 40.0;
    // A look up that reaches the end finds no ceiling but still takes the margin off.
    let open = reach - CEILING_MARGIN;
    let wall_world = BoxWorld::floor(60.0, 0.0, 1.0)
        .with(Solid::level([-1.2, -30.0, 0.0], [-1.19, 30.0, 10.0]))
        .with(Solid::level(
            [-30.0, -30.0, (aim + 30.0) * UNIT],
            [-1.2, 30.0, (aim + 31.0) * UNIT],
        ));
    // A slab 2 cm thick rising along -x from the floor to 4 m high.
    let mut slab = Brush::ramp([-2.5, -30.0, 0.0], [-0.5, 30.0, 4.0], 0, true);
    let plane = slab.planes.last().copied().ok_or("the ramp has no slope")?;
    slab.planes.push(collision::Plane {
        normal: plane.normal.map(|n| -n),
        dist: -plane.dist + 0.02,
    });
    let ramp_world = BrushWorld::new().with(slab);
    let found = |level: sim::Level| {
        let trace = |from, to| stop_short((&level, None), from, to);
        search_ceiling((base, place, place), reach, &trace)
    };
    let behind_wall = found(probe_level("wall behind", wall_world));
    let ramp_foot = found(probe_level("slope behind", ramp_world));
    sim::probe::check(
        behind_wall >= open - 0.01 && ramp_foot >= open - 0.01,
        format!(
            "with a wall behind the player the camera may rise {behind_wall:.1} units and with a slope behind {ramp_foot:.1} (both {open:.1} with no ceiling)"
        ),
    )
}

/// The long-range over-the-shoulder framing (`camera.range = 1.00`,
/// `camera.shoulder = 0.78`) used by the vertical-lag report.
#[cfg(feature = "probes")]
const LONG_SHOULDER_FRAMING: crate::camera_tune::Framing = crate::camera_tune::Framing {
    range: 185.0,
    height: 10.0,
    shoulder: 22.4,
    fov: 80.0,
};

/// Under a flat ceiling 66 units above the aim point at range 185, looking
/// level for a second and then pitching down to 45° in one frame keeps
/// `looking()` within 0.1° of 45° on every frame and stops moving after the
/// first two frames instead of creeping downward at `RISE_UP`.
#[cfg(feature = "probes")]
fn shoulder_pitch_under_ceiling() -> Result<String, String> {
    let (mut at, _) = arena_body()?;
    let aim = shoulder_aim()?;
    let height = (aim + 66.0) * UNIT;
    let level = ceiling_level(Some((height, height)));
    let trace = |from, to| stop_short((&level, None), from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    at.origin = [0.0; 3];
    at.view = [0.0; 3];
    let mut camera = ThirdPerson::default();
    let mut step = |at: &cast::Blended| {
        follow_camera(
            &mut camera,
            (at, &LONG_SHOULDER_FRAMING, damps, [0.0; 2]),
            LONG_SHOULDER_FRAMING.shoulder,
            PROBED_FOLLOW,
            SHOULDER_FRAME_MS,
            &trace,
        );
        (camera.looking()[0], camera.shown)
    };
    for _ in 0..62 {
        step(&at);
    }
    at.view = [45.0, 0.0, 0.0];
    let mut worst_pitch = 0.0f32;
    let mut worst_move = 0.0f32;
    let mut prev = [0.0; 3];
    for frame in 0..32 {
        let (pitch, shown) = step(&at);
        worst_pitch = worst_pitch.max(angles::wrap_180(pitch - 45.0).abs());
        if frame >= 2 {
            worst_move = worst_move.max(apart(shown, prev));
        }
        prev = shown;
    }
    sim::probe::check(
        worst_pitch <= 0.1 && worst_move < 0.01,
        format!(
            "after pitching to 45° under a ceiling, pitch was at most {worst_pitch:.3}° off and the camera moved at most {worst_move:.4} units per frame after frame 2"
        ),
    )
}

/// Sweeping pitch from -75° to 75° in 1° steps at range 185 under a ceiling
/// 66 units above the aim point and over a floor keeps rendered pitch within
/// 0.5° of the view, each step changing pitch by 0.8° to 1.2°, and the aim
/// ray within 0.5° of the view.
#[cfg(feature = "probes")]
fn camera_pitch_follows_view() -> Result<String, String> {
    let (mut at, _) = arena_body()?;
    let aim = shoulder_aim()?;
    let height = (aim + 66.0) * UNIT;
    let level = ceiling_level(Some((height, height)));
    let trace = |from, to| stop_short((&level, None), from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    at.origin = [0.0; 3];
    at.view = [-75.0, 0.0, 0.0];
    let mut camera = ThirdPerson::default();
    let step = |camera: &mut ThirdPerson, at: &cast::Blended| {
        follow_camera(
            camera,
            (at, &LONG_SHOULDER_FRAMING, damps, [0.0; 2]),
            LONG_SHOULDER_FRAMING.shoulder,
            PROBED_FOLLOW,
            SHOULDER_FRAME_MS,
            &trace,
        );
    };
    for _ in 0..62 {
        step(&mut camera, &at);
    }
    let mut worst_err = 0.0f32;
    let mut min_delta = f32::MAX;
    let mut max_delta = 0.0f32;
    let mut worst_turn = 0.0f32;
    let mut prev_pitch: Option<f32> = None;
    for deg in -75..=75 {
        let wanted = deg as f32;
        at.view = [wanted, 0.0, 0.0];
        step(&mut camera, &at);
        let got = camera.looking()[0];
        worst_err = worst_err.max(angles::wrap_180(got - wanted).abs());
        if let Some(prev) = prev_pitch {
            let delta = angles::wrap_180(got - prev);
            min_delta = min_delta.min(delta);
            max_delta = max_delta.max(delta);
        }
        prev_pitch = Some(got);
        let (_, aim_look) = camera_shot(
            (&camera, [0.0; 2], CameraMode::Third),
            (None, None, None),
            (Vec3::ZERO, 0.0),
        );
        let Some(look) = aim_look else {
            return Err(format!("pitch {wanted}° aimed at nothing"));
        };
        let (forward, ..) = sim::math::angle_vectors(at.view);
        let along = sim::math::dot(look.forward, forward);
        let aside = sim::math::mad(look.forward, -along, forward);
        let turn = sim::math::length(aside).atan2(along).to_degrees();
        worst_turn = worst_turn.max(turn);
    }
    sim::probe::check(
        worst_err <= 0.5 && min_delta >= 0.8 && max_delta <= 1.2 && worst_turn < 0.5,
        format!(
            "pitch stayed within {worst_err:.3}° of view, 1° steps changed pitch by {min_delta:.3}°..={max_delta:.3}°, aim ray turned at most {worst_turn:.3}°"
        ),
    )
}

/// In low crouch tunnels (ceilings 2, 4, 6 and 10 units above the aim point,
/// covering flush and just-above-flush ceilings), looking level keeps the
/// full 80-unit range (Q-0016), pitching down 0° to 45° never pushes the
/// camera into the ceiling or inside `BOOM_LEAST`, and adjacent 1° steps
/// change distance by at most 15 units.
#[cfg(feature = "probes")]
fn camera_low_tunnel() -> Result<String, String> {
    let (mut at, _) = arena_body()?;
    let framing = crate::camera_tune::Framing {
        range: 80.0,
        height: 16.0,
        shoulder: 0.0,
        fov: 80.0,
    };
    let aim = at.state.eye_height + framing.height;
    let damps = crate::camera_tune::Tracking::Tight.damps();
    let min_dist = BOOM_LEAST * 45_f32.to_radians().cos() - 0.5;
    let mut bad = Vec::new();
    for over in [2.0f32, 4.0, 6.0, 10.0] {
        let ceiling_z = aim + over;
        let level = ceiling_level(Some((ceiling_z * UNIT, ceiling_z * UNIT)));
        let trace = |from, to| stop_short((&level, None), from, to);
        at.origin = [0.0; 3];
        at.view = [0.0; 3];
        let mut camera = ThirdPerson::default();
        let mut prev_dist: Option<f32> = None;
        for deg in 0..=45 {
            at.view = [deg as f32, 0.0, 0.0];
            follow_camera(
                &mut camera,
                (&at, &framing, damps, [0.0; 2]),
                framing.shoulder,
                PROBED_FOLLOW,
                SHOULDER_FRAME_MS,
                &trace,
            );
            let dist = apart(camera.location, camera.target);
            if deg == 0 && dist < 79.5 {
                bad.push(format!("over={over}: level dist {dist:.2} < 79.5"));
            }
            if camera.shown[2] + CAMERA_BOX > ceiling_z + 0.05 {
                bad.push(format!(
                    "over={over} deg={deg}: top {:.2} > ceiling {ceiling_z:.2}",
                    camera.shown[2] + CAMERA_BOX
                ));
            }
            if dist < min_dist {
                bad.push(format!(
                    "over={over} deg={deg}: dist {dist:.2} < {min_dist:.2}"
                ));
            }
            if let Some(prev) = prev_dist
                && (dist - prev).abs() > 15.0
            {
                bad.push(format!(
                    "over={over} deg={deg}: dist jumped {prev:.2} -> {dist:.2}"
                ));
            }
            prev_dist = Some(dist);
        }
    }
    sim::probe::check(bad.is_empty(), bad.join("; "))
}

/// At range 185 under uneven ceiling patches (70 and 50 units over the aim
/// point), walking at 25° and 55° pitch keeps vertical steps within
/// `SHOULDER_JUMP_MOST`, world 3D steps within 4 units, character-relative
/// 3D steps within 2.5 units, and the camera out of the ceiling.
#[cfg(feature = "probes")]
fn shoulder_under_ceiling_long_range() -> Result<String, String> {
    let aim = shoulder_aim()?;
    let level = ceiling_level(Some(((aim + 70.0) * UNIT, (aim + 50.0) * UNIT)));
    let trace = |from, to| stop_short((&level, None), from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    let ceiling_over = |x: f32| {
        let i = ((x * UNIT - CEILING_START) / CEILING_PATCH).floor() as i32;
        if i % 2 == 0 { aim + 70.0 } else { aim + 50.0 }
    };
    let stand = (1000.0 / SHOULDER_FRAME_MS) as usize;
    let walk = (4000.0 / SHOULDER_FRAME_MS) as usize;
    let mut notes = Vec::new();
    let mut ok = true;
    for pitch in [25.0f32, 55.0] {
        let (mut at, _) = arena_body()?;
        at.origin = [0.0; 3];
        at.view = [pitch, 0.0, 0.0];
        let mut camera = ThirdPerson::default();
        let mut frames = Vec::new();
        for step in 0..stand + walk {
            if step >= stand {
                at.origin[0] += SHOULDER_STRIDE;
            }
            follow_camera(
                &mut camera,
                (&at, &LONG_SHOULDER_FRAMING, damps, [0.0; 2]),
                LONG_SHOULDER_FRAMING.shoulder,
                PROBED_FOLLOW,
                SHOULDER_FRAME_MS,
                &trace,
            );
            if step >= stand {
                let rel: [f32; 3] = std::array::from_fn(|i| camera.shown[i] - at.origin[i]);
                frames.push((camera.shown, rel));
            }
        }
        let mut max_z = 0.0f32;
        let mut max_3d = 0.0f32;
        let mut max_rel = 0.0f32;
        let mut inside = 0usize;
        for w in frames.windows(2) {
            max_z = max_z.max((w[1].0[2] - w[0].0[2]).abs());
            max_3d = max_3d.max(apart(w[1].0, w[0].0));
            max_rel = max_rel.max(apart(w[1].1, w[0].1));
        }
        for (shown, _) in &frames {
            if shown[2] + CAMERA_BOX > ceiling_over(shown[0]) + 0.01 {
                inside += 1;
            }
        }
        if max_z > SHOULDER_JUMP_MOST || max_3d > 4.0 || max_rel > 2.5 || inside > 0 {
            ok = false;
        }
        notes.push(format!(
            "pitch {pitch}°: dz={max_z:.2} d3={max_3d:.2} drel={max_rel:.2} inside={inside}"
        ));
    }
    sim::probe::check(ok, notes.join("; "))
}

/// Looking up at -60° over an open floor keeps exact pitch and pulls in
/// along the view to meet the floor. For a droid whose aim point sits flush
/// on a floor or in front of a sloped wall (fe15561a5), looking up keeps
/// the heading within 1° and never collapses the camera onto the target on
/// the flat floor.
#[cfg(feature = "probes")]
fn camera_over_floor_looking_up() -> Result<String, String> {
    use collision::{Brush, BrushWorld};
    let (mut at, _) = arena_body()?;
    let open = ceiling_level(None);
    let trace_open = |from, to| stop_short((&open, None), from, to);
    let damps = crate::camera_tune::Tracking::Tight.damps();
    let aim = shoulder_aim()?;
    at.origin = [0.0; 3];
    at.view = [-60.0, 0.0, 0.0];
    let mut camera = ThirdPerson::default();
    follow_camera(
        &mut camera,
        (&at, &LONG_SHOULDER_FRAMING, damps, [0.0; 2]),
        LONG_SHOULDER_FRAMING.shoulder,
        PROBED_FOLLOW,
        SHOULDER_FRAME_MS,
        &trace_open,
    );
    let open_pitch = camera.looking()[0];
    let open_dist = apart(camera.location, camera.target);
    let wanted_dist = (aim - CAMERA_BOX) / 60_f32.to_radians().sin();
    let mut bad = Vec::new();
    if (open_pitch + 60.0).abs() > 0.1 {
        bad.push(format!("open -60° pitch was {open_pitch:.2}°"));
    }
    if (open_dist - wanted_dist).abs() > 2.0 {
        bad.push(format!(
            "open -60° dist {open_dist:.2}, expected {wanted_dist:.2}"
        ));
    }

    let droid_framing = crate::camera_tune::Framing {
        range: 80.0,
        height: 4.1,
        shoulder: 0.0,
        fov: 80.0,
    };
    let ramp = probe_level(
        "floor and slope behind",
        BrushWorld::new()
            .with(Brush::cuboid([-30.0, -30.0, -1.0], [30.0, 30.0, 0.0]))
            .with(Brush::ramp([-2.5, -30.0, 0.0], [-0.5, 30.0, 4.0], 0, true)),
    );
    for (name, level, check_dist) in [("flat", &open, true), ("slope", &ramp, false)] {
        let trace = |from, to| stop_short((level, None), from, to);
        for pitch in [-30.0f32, -60.0] {
            let mut droid = at;
            droid.origin = [0.0; 3];
            droid.state.eye_height = 0.0;
            droid.view = [pitch, 20.0, 0.0];
            let mut cam = ThirdPerson::default();
            follow_camera(
                &mut cam,
                (&droid, &droid_framing, damps, [0.0; 2]),
                0.0,
                PROBED_FOLLOW,
                SHOULDER_FRAME_MS,
                &trace,
            );
            let yaw_off = angles::wrap_180(cam.looking()[1] - 20.0).abs();
            let dist = apart(cam.location, cam.target);
            if yaw_off > 1.0 {
                bad.push(format!("{name} pitch {pitch}: yaw off {yaw_off:.2}°"));
            }
            if check_dist && dist < 10.0 {
                bad.push(format!("{name} pitch {pitch}: collapsed to {dist:.2}"));
            }
        }
    }
    sim::probe::check(
        bad.is_empty(),
        if bad.is_empty() {
            format!("open -60°: pitch {open_pitch:.2}°, dist {open_dist:.2}; droid flat/slope ok")
        } else {
            bad.join("; ")
        },
    )
}

/// When `location` collapses onto `target`, `looking()` preserves both the
/// last pitch and yaw and `camera_shot` aims along that preserved direction.
#[cfg(feature = "probes")]
fn looking_fallback_at_target() -> Result<String, String> {
    let camera = ThirdPerson {
        target: [10.0, 20.0, 30.0],
        location: [10.0, 20.0, 30.0],
        last_yaw: 135.0,
        last_pitch: -42.0,
        started: true,
        ..ThirdPerson::default()
    };
    let got = camera.looking();
    let (_, aim) = camera_shot(
        (&camera, [0.0; 2], CameraMode::Third),
        (None, None, None),
        (Vec3::ZERO, 60.0),
    );
    let wanted_fwd = sim::math::angle_vectors([-42.0, 135.0, 0.0]).0;
    let err = aim.map_or(f32::MAX, |look| {
        sim::math::length(std::array::from_fn(|i| look.forward[i] - wanted_fwd[i]))
    });
    sim::probe::check(
        got == [-42.0, 135.0, 0.0] && err < 1e-4,
        format!("looking={got:?}, forward_err={err:.6}"),
    )
}

/// The hold bits the view adds to every command of its player's own
/// character (`sim_host::CameraAim`), from the bits it added the frame
/// before (`was`) and whether the player looks through the own eyes in
/// first person (`eyes`).
///
/// - `KEEP_OUT` is always held, so the weapon in hand stays out after a
///   fight until the holster key puts it away.
/// - The low ready's `LOWERED` stays as the holster key left it
///   (`holster_view`).
/// - `EYES` is held while the player looks through the own eyes. A gun
///   raised to the eye then fires from the crosshair line, under which the
///   view holds it, so its bolt flies along the sights (`sim::shot_muzzle`).
pub(crate) fn own_holds(was: u16, eyes: bool) -> u16 {
    let eyes = if eyes { sim::holds::EYES } else { 0 };
    sim::holds::KEEP_OUT | (was & sim::holds::LOWERED) | eyes
}

/// The probe of the own commands' hold bits (`own_holds`, `kjk sim probes
/// --only "first person guns"`). Through the own eyes the commands hold
/// `EYES`, and seen from behind they do not. Going from the eyes to the
/// camera behind drops `EYES` again. `KEEP_OUT` is held either way. The low
/// ready's bit stays as it was, held or not.
#[cfg(feature = "probes")]
pub(crate) fn own_eyes_held() -> Result<String, String> {
    use sim::holds::{EYES, KEEP_OUT, LOWERED};
    let cases = [
        (0, true, KEEP_OUT | EYES),
        (0, false, KEEP_OUT),
        (KEEP_OUT | EYES, false, KEEP_OUT),
        (LOWERED, true, KEEP_OUT | LOWERED | EYES),
        (LOWERED | EYES, false, KEEP_OUT | LOWERED),
    ];
    let wrong: Vec<_> = cases
        .iter()
        .filter(|&&(was, eyes, wanted)| own_holds(was, eyes) != wanted)
        .map(|&(was, eyes, wanted)| (was, eyes, own_holds(was, eyes), wanted))
        .collect();
    sim::probe::check(
        wrong.is_empty(),
        format!(
            "{} cases; wrong (was, through the eyes, got, wanted): {wrong:?}",
            cases.len()
        ),
    )
}

/// The probes of the camera while the watched character aims (run with
/// the aim pose's, `kjk sim probes --only "aim pose"`). The aimed framing
/// comes in closer, moves out over the shoulder and narrows the field of
/// view to 75%. The camera eases there with the sim's raise and never
/// jumps, and the crosshair line the sim shoots along still runs through
/// the camera along its view. In first person only the field of view
/// narrows, and the eye stays where it was.
#[cfg(feature = "probes")]
pub fn aim_camera_probes() -> sim::probe::Checks {
    vec![
        ("aim_framing", aim_framing()),
        ("aim_camera_eases", aim_camera_eases()),
        ("aim_camera_on_line", aim_camera_on_line()),
        ("aim_first_person", aim_first_person()),
    ]
}

/// One sim step (ms): the camera probes take a frame per step.
#[cfg(feature = "probes")]
const AIM_STEP_MS: u32 = 8;

/// The largest share of the whole narrowing one frame may make.
#[cfg(feature = "probes")]
const AIM_FRAME_MOST: f32 = 0.15;

/// JA's camera aimed: closer, wider over the shoulder, narrower, no higher.
#[cfg(feature = "probes")]
fn aim_framing() -> Result<String, String> {
    use crate::camera_tune::{AIM_FOV, AIM_RANGE, AIM_SHOULDER, Framing};
    let ja = Framing {
        range: 80.0,
        height: 16.0,
        shoulder: 20.0,
        fov: 80.0,
    };
    // `share` of the way from JA's camera to its aimed framing, each
    // number worked out on its own.
    let want = |share: f32| {
        let toward = |from: f32, factor: f32| from + (from * factor - from) * share;
        Framing {
            range: toward(ja.range, AIM_RANGE),
            height: ja.height,
            shoulder: toward(ja.shoulder, AIM_SHOULDER),
            fov: toward(ja.fov, AIM_FOV),
        }
    };
    let near = |a: Framing, b: Framing| {
        let [a, b] = [a, b].map(|f| [f.range, f.height, f.shoulder, f.fov]);
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    };
    let wrong: Vec<String> = [1.0, 0.0, 0.5]
        .into_iter()
        .filter(|&share| !near(ja.aimed(share), want(share)))
        .map(|share| {
            format!(
                "aimed({share}) is {:?}, not {:?}",
                ja.aimed(share),
                want(share)
            )
        })
        .collect();
    let full = want(1.0);
    sim::probe::check(
        wrong.is_empty(),
        if wrong.is_empty() {
            format!(
                "aimed fully, JA's camera stands {} back and {} to the side and sees {}°",
                full.range, full.shoulder, full.fov
            )
        } else {
            wrong.join("; ")
        },
    )
}

/// The arena's player body: where it stands and how it fights.
#[cfg(feature = "probes")]
fn arena_body() -> Result<(cast::Blended, sim::combat::Fighter), String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|error| error.to_string())?;
    let body = *world
        .snapshot()
        .body(sim::Seat(0))
        .ok_or("the arena has no body")?;
    let (Some(state), Some(fighter)) = (body.player, body.fighter) else {
        return Err("the arena's body is no fighter".into());
    };
    let at = cast::Blended {
        state,
        origin: state.origin,
        view: state.view,
        alive: true,
        dead: false,
        fighter: Some(fighter),
        taken_ms: 0.0,
        thrown_at: None,
    };
    Ok((at, fighter))
}

/// The third-person camera with the guns' framing, a frame per sim step
/// while the body holds [Aim] for 400 ms after standing 2 s with its gun
/// readied. Each frame says the framing and the camera after it moved.
#[cfg(feature = "probes")]
fn aim_frames() -> Result<Vec<(crate::camera_tune::Framing, ThirdPerson)>, String> {
    let (mut at, mut fighter) = arena_body()?;
    let tune = crate::camera_tune::CameraTune::default();
    let mut camera = ThirdPerson::default();
    let open = |_: [f32; 3], to: [f32; 3]| to;
    let settle = 2000 / AIM_STEP_MS;
    let aim = 2 * rules::weapons::aim::IN_MS / AIM_STEP_MS;
    let mut frames = Vec::new();
    for step in 0..settle + aim {
        fighter.shooting.aim_step(step >= settle, AIM_STEP_MS);
        at.fighter = Some(fighter);
        let framing = watched_framing(&tune, (1.0, 1.0), at.fighter.as_ref(), 0.0);
        let frame_ms = AIM_STEP_MS as f32;
        let damps = tune.tracking.damps();
        follow_camera(
            &mut camera,
            (&at, &framing, damps, [0.0; 2]),
            framing.shoulder,
            PROBED_FOLLOW,
            frame_ms,
            &open,
        );
        // As `View::third_person` keeps it, for the field of view's lookup.
        camera.framing = framing;
        if step + 1 >= settle {
            frames.push((framing, camera));
        }
    }
    Ok(frames)
}

/// The body raises its gun over 200 ms: the field of view narrows at every
/// frame, ends at 75% of the guns' framing's, and no frame narrows it by
/// more than `AIM_FRAME_MOST` of the whole way.
#[cfg(feature = "probes")]
fn aim_camera_eases() -> Result<String, String> {
    let fovs: Vec<f32> = aim_frames()?
        .iter()
        .map(|(framing, _)| framing.fov)
        .collect();
    let (Some(&from), Some(&to)) = (fovs.first(), fovs.last()) else {
        return Err("no frames".into());
    };
    let travel = from - to;
    let widens = fovs.windows(2).filter(|w| w[1] > w[0] + 1e-4).count();
    let most = (fovs.windows(2).map(|w| w[0] - w[1])).fold(0.0, f32::max);
    let gun = crate::camera_tune::CameraTune::default()
        .gun
        .ok_or("no guns' framing")?
        .fov;
    let share = to / gun;
    sim::probe::check(
        widens == 0
            && (share - crate::camera_tune::AIM_FOV).abs() < 1e-3
            && most <= travel * AIM_FRAME_MOST,
        format!(
            "{from:.1}° narrows to {to:.1}° ({:.0}% of the guns' {gun:.0}°); {widens} frames widen it; the largest frame narrows it {most:.2}° ({:.0}% of the way)",
            100.0 * share,
            100.0 * most / travel.max(1e-6)
        ),
    )
}

/// At every frame of the raise, the crosshair line the sim shoots along
/// (the camera's place turned into the command's aim) runs within a
/// rounding step of the camera, along the camera's own view. So a shot
/// fired while the camera moves goes where the reticle shows. The camera
/// also comes in by a third and goes out over the shoulder.
#[cfg(feature = "probes")]
fn aim_camera_on_line() -> Result<String, String> {
    let (at, _) = arena_body()?;
    let frames = aim_frames()?;
    let player = at.state;
    let (forward, ..) = sim::math::angle_vectors(player.view);
    let mut most_off = 0.0f32;
    let mut most_turn = 0.0f32;
    let mut aimless = 0;
    for (_, camera) in &frames {
        let (_, aim) = camera_shot(
            (camera, [0.0; 2], CameraMode::Third),
            (None, None, None),
            (Vec3::ZERO, 0.0),
        );
        let Some(look) = aim else {
            aimless += 1;
            continue;
        };
        let from = look.from.map(|metres| metres / UNIT);
        let command_aim = sim::combat::mind::aim_for(&player, from);
        let line = sim::combat::mind::crosshair(&motion::MotionState {
            command_aim,
            ..player
        });
        let off = sim::math::sub(from, line);
        let across = sim::math::mad(off, -sim::math::dot(off, forward), forward);
        most_off = most_off.max(sim::math::length(across));
        // The angle from the look's part across the view, which keeps its
        // precision where an arc cosine near 1 would not.
        let along = sim::math::dot(look.forward, forward);
        let aside = sim::math::mad(look.forward, -along, forward);
        let turn = sim::math::length(aside).atan2(along).to_degrees();
        most_turn = most_turn.max(turn);
    }
    let reach = |camera: &ThirdPerson| {
        let apart: [f32; 3] = std::array::from_fn(|i| camera.location[i] - camera.target[i]);
        (sim::math::length(apart), camera.side)
    };
    let ((first_range, first_side), (last_range, last_side)) = match (frames.first(), frames.last())
    {
        (Some((_, first)), Some((_, last))) => (reach(first), reach(last)),
        _ => return Err("no frames".into()),
    };
    let rounding = sim::combat::mind::AIM_STEP * 0.5 * 3f32.sqrt();
    sim::probe::check(
        aimless == 0
            && most_off <= rounding
            && most_turn < 0.01
            && last_range < first_range
            && last_side > first_side,
        format!(
            "the camera goes from {first_range:.1} back and {first_side:.1} aside to {last_range:.1} and {last_side:.1}; the sim's line runs at most {most_off:.2} units off it (a rounding step is {rounding:.2}) and turns {most_turn:.4}° from its view; {aimless} frames aim at nothing"
        ),
    )
}

/// In first person, the field of view at full aim is 75% of the guns'
/// framing's, and the camera stays at the eyes. The field of view comes
/// through the same lookup the frame's camera uses (`framed_fov`), from the
/// camera as it follows the raise, so a lookup that skipped the aimed
/// framing would show no narrowing.
#[cfg(feature = "probes")]
fn aim_first_person() -> Result<String, String> {
    let frames = aim_frames()?;
    let (Some((lowered, low_camera)), Some((raised, high_camera))) =
        (frames.first(), frames.last())
    else {
        return Err("no frames".into());
    };
    let tune = crate::camera_tune::CameraTune::default();
    let eye = [1.0, 2.0, 1.6];
    let looking = [5.0, 30.0, 0.0];
    let shot = |camera: &ThirdPerson| {
        camera_shot(
            (camera, [0.0; 2], CameraMode::First),
            (None, None, Some((eye, looking))),
            (Vec3::ZERO, framed_fov(camera, &tune)),
        )
    };
    let ((low_at, _, low_fov), _) = shot(low_camera);
    let ((high_at, _, high_fov), _) = shot(high_camera);
    let wanted = [lowered, raised].map(|framing| framing.vertical_fov(FOV_DEGREES));
    let share = raised.fov / lowered.fov;
    sim::probe::check(
        (share - crate::camera_tune::AIM_FOV).abs() < 1e-3
            && (low_fov - wanted[0]).abs() < 1e-3
            && (high_fov - wanted[1]).abs() < 1e-3
            && high_fov < low_fov
            && low_at == eye
            && high_at == eye,
        format!(
            "the field of view goes from {:.1}° to {:.1}° across ({:.0}%), {low_fov:.1}° to {high_fov:.1}° up and down (the framings give {:.1}° and {:.1}°); the eye stands at {low_at:?}, then {high_at:?}",
            lowered.fov,
            raised.fov,
            100.0 * share,
            wanted[0],
            wanted[1]
        ),
    )
}

/// Hands `combat_fx` the own shots and bolts found since the last frame,
/// the own time's lead, and the others' bodies as drawn now.
fn publish_fire(view: &mut View, fire: &mut OwnFire) {
    let me = view.me.filter(|_| view.own.active);
    fire.me = me;
    fire.shift = me.map(|_| view.own.render_ms - view.render_ms);
    fire.shots.append(&mut view.own.shots);
    fire.bolts.append(&mut view.own.bolts);
    fire.bodies.clear();
    let own_ms = view.own.render_ms;
    let shown = view
        .own
        .history
        .iter()
        .rev()
        .find(|s| s.time_ms as f64 <= own_ms)
        .or(view.own.history.first());
    let is = me.and_then(|me| shown.and_then(|s| cast::entity(s, me)));
    fire.own = is.copied();
    if let Some(is) = is {
        let ms = view.render_ms;
        fire.bodies = bodies_as_drawn(&view.level, (&view.history, ms), is, |_| true);
        if let Some(current) = view.history.last() {
            let objects = Instances::in_snapshot(&view.level, current);
            fire.bodies
                .extend(current.shootable_mines((&view.level, &objects)));
        }
    }
}

/// Where a body's model stands with its soles at `soles` (game space,
/// metres), turned as the scene turns it.
fn body_base(soles: Vec3) -> Transform {
    Transform::from_translation(soles)
        .with_rotation(Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2))
}

/// Each node of `rig`'s body in the world in the pose `posed`, standing at
/// `soles`, as the scene places them (game space, metres).
fn posed_world(rig: &BodyRig, posed: &asset_ja::rig::Posed, soles: Vec3) -> Vec<Transform> {
    let rotations: BTreeMap<usize, Quat> = posed.rotations.iter().copied().collect();
    let base = body_base(soles);
    let mut world: Vec<Transform> = Vec::with_capacity(rig.rest.len());
    for (index, &(parent, rest, rest_rotation)) in rig.rest.iter().enumerate() {
        let mut local = Transform::from_translation(rest)
            .with_rotation(*rotations.get(&index).unwrap_or(&rest_rotation));
        if let Some(&(_, offset)) = posed
            .root
            .iter()
            .chain(&posed.weapons)
            .find(|m| m.0 == index)
        {
            local.translation = rest + rig.animation_scale * offset;
        }
        let parent = parent.and_then(|p| world.get(p).copied()).unwrap_or(base);
        world.push(parent * local);
    }
    world
}

/// One line of the trace: the body's traced nodes in the world, as the
/// scene places them, and a joined player's correction (units).
fn write_trace(
    file: &mut std::io::BufWriter<std::fs::File>,
    traced: &[usize],
    rig: &BodyRig,
    posed: &asset_ja::rig::Posed,
    (soles, ms, correction): (Vec3, f64, f32),
    state: &motion::MotionState,
) {
    use std::io::Write as _;
    let world = posed_world(rig, posed, soles);
    let base = body_base(soles);
    let drawn = traced
        .iter()
        .map(|&n| world.get(n).map_or(Vec3::ZERO, |t| t.translation));
    let ja = posed.ja_arms.iter().map(|&p| base.transform_point(p));
    let cells: Vec<String> = drawn
        .chain(ja)
        .flat_map(|p| [p.x, p.y, p.z].map(|v| format!("{v:.4}")))
        .collect();
    let _ = writeln!(
        file,
        "{ms:.2},{},{},{},{correction:.2}",
        state.legs.anim.name(),
        state.torso.anim.name(),
        cells.join(",")
    );
    let _ = file.flush();
}

/// How far from its soles a `camerahook` may be taken (metres): farther,
/// the node is not placed yet.
const HOOK_REACH: f32 = 4.0;
/// The dialog camera's field of view (degrees): KOTOR's at every shot it
/// sets up, and an animated line's when it sets none (Q-0141).
const DIALOG_FOV: f32 = 55.0;
/// The first `AnimList` value naming a `dialoganimations.2da` row.
const FIRST_DIALOG_ANIMATION: u16 = 10000;
/// The pairs whose side the dialog camera remembers, each conversation.
const PAIRS_KEPT: usize = 4;

/// A line's `CameraAngle` as its conversation resolved it (S6, Q-0230): the
/// close-up of the speaker, over the listener's shoulder, the wide two-shot,
/// no shot of its own, the shot kept, and a placed camera.
const ANGLE_CLOSE: u8 = 1;
const ANGLE_SHOULDER: u8 = 2;
const ANGLE_WIDE: u8 = 3;
const ANGLE_NONE: u8 = 4;
const ANGLE_KEEP: u8 = 5;
pub(crate) const ANGLE_PLACED: u8 = 6;

/// Cutscene stunt clips by stunt model and clip name (`None`: the model
/// has no such clip).
type StuntClips = BTreeMap<(String, String), Option<Arc<AnimationIr>>>;

/// By stunt model, clip and head model: the copy of the clip that holds the
/// head's rigid nodes at the head's own rest, or `None` when the head plays
/// the clip as it is.
type StuntHeadClips = BTreeMap<(String, String, String), Option<Arc<AnimationIr>>>;

/// A camera's place (game space, metres), view angles and vertical field
/// of view (degrees).
pub type TalkShot = ([f32; 3], [f32; 3], f32);

/// The own eyes' place (game space, metres) and view angles (degrees).
type EyeShot = ([f32; 3], [f32; 3]);

/// What a conversation's camera is placed from: the area's cameras, the
/// dialog animations' close-up pull-backs, the conversations' camera
/// models, the scene as last drawn.
struct TalkScene<'a> {
    placed: &'a [PlacedCamera],
    /// `dialoganimations.2da`'s `CU_PB_Range` by row
    /// (`LoadedScene::pull_backs`).
    pull_backs: &'a [f32],
    models: &'a BTreeMap<String, Arc<ModelIr>>,
    /// Where a node entity was drawn last frame (game space, metres).
    drawn: &'a dyn Fn(Entity) -> Option<Vec3>,
}

/// The conversation `seat`'s screens show (`dialogue_view::shown`): while
/// it watches, the one holding the party member its camera follows.
fn talk_shown(view: &View, seat: sim::Seat) -> Option<&sim::script::dialogue::Conversation> {
    crate::dialogue_view::shown(view.history.last()?, seat, view.watching)
}

/// Where the camera stands, what it looks at and how wide while `seat`'s
/// screen shows a conversation (`talk_shown`), in KOTOR's order (S6): its
/// camera model's clip for the line (`animated_shot`), else the area's
/// placed camera a script cut to or the line names (`line_camera`), else
/// KOTOR's dialog camera on the line's pair as the line's start set it up
/// (`DialogShot::set_up`), following them as they move. A DLG with a
/// camera model films its lines without a clip the same way. The line's
/// camera fields are its entry's, while the replies are offered the first
/// reply's. Its pair is the line's (`cast::line_pair`): the player is
/// filmed like any speaker.
fn talk_camera(
    view: &View,
    seat: sim::Seat,
    (soles, ms): (Vec3, f64),
    scene: &TalkScene,
) -> Option<TalkShot> {
    let latest = view.history.last()?;
    let talk = talk_shown(view, seat)?;
    let mut current = view
        .dialog_shot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut sides = view
        .sides
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    line_shot(
        (&view.level, latest, talk, ms),
        (scene.placed, scene.pull_backs, scene.models),
        (&mut current, &mut sides),
        &|id| head_point(view, id, (soles, ms), scene.drawn),
        &|from, to| blocked(view, from, to),
    )
    .map(|(_, shot)| shot)
}

/// Where a line is filmed from (`talk_camera`), and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShotKind {
    /// Its camera model's clip.
    Animated,
    /// The area's placed camera of this id.
    Placed(i32),
    /// KOTOR's dialog camera at this angle (1 to 3), on this pair.
    Dialog(u8, (SimId, SimId)),
}

/// `talk`'s shot in `latest` at `ms` (`talk_camera`, which see), the
/// dialog shot under way kept in `current` and the sides chosen in `sides`;
/// the bodies' heads as `head` has them, the walls as `walls` does.
fn line_shot(
    (level, latest, talk, ms): (
        &sim::Level,
        &Snapshot,
        &sim::script::dialogue::Conversation,
        f64,
    ),
    (placed, pull_backs, models): (&[PlacedCamera], &[f32], &BTreeMap<String, Arc<ModelIr>>),
    (current, sides): (&mut Option<DialogShot>, &mut Sides),
    head: &dyn Fn(SimId) -> Option<Vec3>,
    walls: &dyn Fn(Vec3, Vec3) -> bool,
) -> Option<(ShotKind, TalkShot)> {
    // An animated or a placed line leaves the last dialog shot as it was,
    // so a line of angle 5 or 4 after one keeps that shot (`kept`)
    // [verify: the exe likely makes the previous line's pair face each
    // other again instead].
    if let Some(shot) = animated_shot(level, talk, models, ms) {
        return Some((ShotKind::Animated, shot));
    }
    let dlg = level
        .scripts()
        .and_then(|scripts| scripts.dialogue(&talk.dialog));
    let cast::LinePair {
        speaker,
        listener,
        player,
        offered,
    } = cast::line_pair(latest, talk);
    let node = dlg.and_then(|dlg| match offered {
        true => dlg.replies.get(*talk.replies.first()? as usize),
        false => dlg.entries.get(talk.entry as usize),
    });
    let named = node
        .filter(|_| talk.angle == ANGLE_PLACED)
        .map(|node| node.camera_id);
    if let Some(camera) = line_camera(talk, named, placed) {
        return Some((ShotKind::Placed(camera.id), placed_shot(camera)));
    }
    let line = (talk.id, talk.shown_ms, offered);
    let shot = match *current {
        Some(shot) if shot.line == line => shot,
        before => {
            let start = LineStart {
                line,
                angle: talk.angle,
                pair: (speaker, listener),
                heads: (head(speaker)?, head(listener)?),
                heights: node.map_or((0.0, 0.0), |node| (node.cam_height, node.target_height)),
                pull_back: node.and_then(|node| {
                    speaker_pull_back((latest, level), talk, node, (speaker, player), pull_backs)
                }),
            };
            let shot = DialogShot::set_up(&start, before, sides, walls);
            *current = Some(shot);
            shot
        }
    };
    let heads = (head(shot.pair.0)?, head(shot.pair.1)?);
    let angle = if shot.close { ANGLE_CLOSE } else { shot.angle };
    let kind = ShotKind::Dialog(angle, shot.pair);
    let (eye, target) = shot.film(heads.0, heads.1);
    let filmed = (
        eye.to_array(),
        angles::look_angles((target - eye).to_array()),
        DIALOG_FOV,
    );
    let fading_out = latest.fade.is_some_and(|fade| fade.out);
    Some((kind, sides.frame(line, (heads, fading_out), filmed)))
}

/// The shots a conversation's lines are filmed from, followed line by line
/// as the view follows them (`line_shot`), for `kjk dialogue check`.
#[cfg(feature = "probes")]
#[derive(Default)]
pub struct LineShots {
    current: Option<DialogShot>,
    sides: Sides,
}

#[cfg(feature = "probes")]
impl LineShots {
    /// `talk`'s shot in `latest` at `ms` (sim ms): how it is filmed, the
    /// eye (game space, metres), its view angles and its vertical field of
    /// view (degrees).
    pub fn shot(
        &mut self,
        (level, latest, talk, ms): (
            &sim::Level,
            &Snapshot,
            &sim::script::dialogue::Conversation,
            f64,
        ),
        (placed, pull_backs, models): (&[PlacedCamera], &[f32], &BTreeMap<String, Arc<ModelIr>>),
        head: &dyn Fn(SimId) -> Option<Vec3>,
        walls: &dyn Fn(Vec3, Vec3) -> bool,
    ) -> Option<(ShotKind, TalkShot)> {
        line_shot(
            (level, latest, talk, ms),
            (placed, pull_backs, models),
            (&mut self.current, &mut self.sides),
            head,
            walls,
        )
    }
}

/// Stabilizes a character's vertical `head_drop` (metres) for the dialog
/// camera: small standing offsets (< 0.03 m) snap to 0, breathing fluctuations
/// within a 0.06 m deadband leave the held target unchanged, larger posture
/// transitions (such as kneeling or a 0.24 m lightsaber stance) ease smoothly
/// toward the live drop (`tau = 0.08 s`), and gaps longer than 250 ms re-seed
/// from the live drop.
fn settle_head_drop(state: Option<(f32, f32, f64)>, live: f32, ms: f64) -> (f32, f32, f64) {
    const SNAP_M: f32 = 0.03;
    const DEADBAND_M: f32 = 0.06;
    const TAU_S: f32 = 0.08;
    const GAP_MS: f64 = 250.0;

    let live = live.max(0.0);
    let snap = |d: f32| if d < SNAP_M { 0.0 } else { d };
    let Some((held, target, last_ms)) = state else {
        let seeded = snap(live);
        return (seeded, seeded, ms);
    };
    let dt_ms = ms - last_ms;
    if dt_ms < 0.0 || dt_ms > GAP_MS {
        let seeded = snap(live);
        return (seeded, seeded, ms);
    }
    let next_target = if (live - target).abs() > DEADBAND_M {
        snap(live)
    } else {
        target
    };
    let dt = (dt_ms / 1000.0) as f32;
    let next_held = if dt <= 0.0 {
        held
    } else if (held - next_target).abs() < 1e-5 {
        next_target
    } else {
        let eased = next_target + (held - next_target) * (-dt / TAU_S).exp();
        if next_target == 0.0 && eased < 1e-4 {
            0.0
        } else {
            eased
        }
    };
    (next_held, next_target, ms)
}

/// Where `id`'s head is for the dialog camera (game space, metres): its
/// stabilized `camerahook` anchor (`Cast::camera_anchor`), lowered by a
/// filtered vertical head drop (`settle_head_drop`) so crouched/combat stances
/// frame lower without breathing or talking head-bob shaking the camera; else
/// its soles raised by its own model's height and 0.1 m (`Cast::talk_height`),
/// else by a human's (`cast::HEAD_M`). The own body stands at `soles`, as
/// predicted.
fn head_point(
    view: &View,
    id: SimId,
    (soles, ms): (Vec3, f64),
    drawn: &dyn Fn(Entity) -> Option<Vec3>,
) -> Option<Vec3> {
    let feet = if view.me == Some(id) {
        soles
    } else {
        match cast::blended(&view.history, id, ms) {
            Some(at) => cast::soles(at.origin),
            None => Vec3::from_array(cast::entity(view.history.last()?, id)?.position),
        }
    };
    let hook = view.cast.camera_anchor(id, feet, drawn).map(|anchor| {
        let live_drop = view.cast.head_drop(id, drawn).unwrap_or(0.0);
        let filtered = if let Ok(mut drops) = view.head_drops.lock() {
            let next = settle_head_drop(drops.get(&id).copied(), live_drop, ms);
            drops.insert(id, next);
            next.0
        } else {
            settle_head_drop(None, live_drop, ms).0
        };
        anchor - Vec3::Z * filtered
    });
    let height = view.cast.talk_height(id).unwrap_or(cast::HEAD_M);
    Some(
        hook.filter(|hook| hook.distance(feet) <= HOOK_REACH)
            .unwrap_or(feet + Vec3::Z * height),
    )
}

/// The close-up pull-back (metres) of the talk clip line `node`'s
/// `AnimList` gives `speaker` (`player` the list's "player"): its
/// `dialoganimations.2da` row's `CU_PB_Range` (`pull_backs`), the row the
/// value less 10000; none where it gives the speaker no talk clip. Under a
/// millimetre is 0.
fn speaker_pull_back(
    (latest, level): (&Snapshot, &sim::Level),
    talk: &sim::script::dialogue::Conversation,
    node: &fmt_odyssey::dlg::Node,
    (speaker, player): (SimId, SimId),
    pull_backs: &[f32],
) -> Option<f32> {
    let objects = Instances::in_snapshot(level, latest);
    let (_, value) = node.anims.iter().find(|(tag, _)| {
        let who = sim::script::dialogue::participant(tag, (SimId(talk.owner.0), player), |tag| {
            cast::tagged(latest, &objects, tag)
        });
        who == Some(speaker)
    })?;
    let row = value.checked_sub(FIRST_DIALOG_ANIMATION)?;
    let pull_back = pull_backs.get(usize::from(row)).copied().unwrap_or(0.0);
    Some(if pull_back.abs() < 0.001 {
        0.0
    } else {
        pull_back
    })
}

/// What a line's start gives the dialog camera (S6): the line
/// (conversation, when it showed, whether the replies are up), its
/// resolved `CameraAngle`, its pair (A, B) and their heads (game space,
/// metres), its `CamHeightOffset` and `TarHeightOffset`, and the speaker's
/// close-up pull-back, none where its talk clip gives none.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LineStart {
    line: (u32, u64, bool),
    angle: u8,
    pair: (SimId, SimId),
    heads: (Vec3, Vec3),
    heights: (f32, f32),
    pull_back: Option<f32>,
}

/// KOTOR's dialog camera as a line's start sets it up (S6): the line, the
/// angle asked (1 to 3), the pair it films (A, B), its side (±1,
/// `Sides::side`), whether a wall on its sight line dropped it to the
/// close-up, the speaker's close-up pull-back, and the line's offsets. Each
/// frame films the pair where they stand (`film`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct DialogShot {
    line: (u32, u64, bool),
    angle: u8,
    pair: (SimId, SimId),
    side: f32,
    close: bool,
    pull_back: f32,
    heights: (f32, f32),
}

impl DialogShot {
    /// The shot `start` sets up, the shot `before` it under way, the sides
    /// chosen so far `sides`, and whether a wall stands between two points
    /// as `walls` says:
    /// - a kept shot carries on (`kept`);
    /// - else the angle (any other but 2 and 3 the close-up) on the pair, on
    ///   the pair's side; where a wall stands between the eye and the
    ///   speaker's head (for the wide shot the midpoint or either head), the
    ///   close-up with no pull-back for the whole line. The eye is never
    ///   pulled in. The pull-back is the speaker's talk clip's, else the one
    ///   before carries on.
    fn set_up(
        start: &LineStart,
        before: Option<DialogShot>,
        sides: &mut Sides,
        walls: &dyn Fn(Vec3, Vec3) -> bool,
    ) -> DialogShot {
        let before = before.filter(|shot| shot.line.0 == start.line.0);
        if let Some(shot) = kept(start.angle, before) {
            return DialogShot {
                line: start.line,
                ..shot
            };
        }
        let angle = match start.angle {
            ANGLE_SHOULDER | ANGLE_WIDE => start.angle,
            _ => ANGLE_CLOSE,
        };
        let (a, b) = start.heads;
        let side = sides.side(start.line.0, start.pair, |side| {
            blocked_lines(start.heads, side, start.heights, walls)
        });
        let shot = DialogShot {
            line: start.line,
            angle,
            pair: start.pair,
            side,
            close: false,
            pull_back: start
                .pull_back
                .or(before.map(|shot| shot.pull_back))
                .unwrap_or(0.0),
            heights: start.heights,
        };
        let (eye, _) = shot.film(a, b);
        let sights = match angle {
            ANGLE_WIDE => vec![(a + b) / 2.0, a, b],
            _ => vec![a],
        };
        let close = sights.into_iter().any(|to| walls(eye, to));
        DialogShot { close, ..shot }
    }

    /// The eye and what it looks at (game space, metres) with A's and B's
    /// heads at `a` and `b`: the close-up with no pull-back where a wall
    /// dropped it.
    fn film(&self, a: Vec3, b: Vec3) -> (Vec3, Vec3) {
        let (angle, pull_back) = if self.close {
            (ANGLE_CLOSE, 0.0)
        } else {
            (self.angle, self.pull_back)
        };
        let (cam_h, tar_h) = self.heights;
        dialog_shot(angle, a, b, self.side, pull_back, cam_h, tar_h)
    }
}

/// The shot `before` (of the same conversation) a line of angle `angle`
/// keeps, pair and all: 5 keeps it, and so does 4 (KOTOR's dialog camera
/// has no shot for it [verify]); 3 after 3 keeps it too. None for the
/// others, or with no shot before. After an animated or a placed line,
/// `before` is the last dialog shot ahead of it [verify: the exe likely
/// has the previous line's pair face each other again].
fn kept(angle: u8, before: Option<DialogShot>) -> Option<DialogShot> {
    match angle {
        ANGLE_NONE | ANGLE_KEEP => before,
        ANGLE_WIDE => before.filter(|shot| shot.angle == ANGLE_WIDE),
        _ => None,
    }
}

/// The sides the dialog camera chose for the pairs of conversation `id`:
/// side 1 or 2 by pair (A, B), at most `PAIRS_KEPT`.
#[derive(Debug, Default)]
struct Sides {
    id: Option<u32>,
    pairs: Vec<((SimId, SimId), u8)>,
    framed: Option<Framed>,
}

/// The line's dialog shot as last filmed: the line, the pair's heads then, what
/// it filmed, and whether one of the pair has jumped since.
#[derive(Debug, Clone, Copy)]
struct Framed {
    line: (u32, u64, bool),
    heads: (Vec3, Vec3),
    shot: TalkShot,
    jumped: bool,
}

impl Framed {
    /// Whether a head left where it was by more than a body walks in a frame.
    fn jumped_from(&self, heads: (Vec3, Vec3)) -> bool {
        const JUMP_M: f32 = 3.0;
        self.heads.0.distance(heads.0) > JUMP_M || self.heads.1.distance(heads.1) > JUMP_M
    }
}

impl Sides {
    /// What `line` films this frame, its pair's heads at `heads`: `filmed`,
    /// from where the pair stand now, as TSL's dialog camera re-aims each
    /// frame on its shot's two bodies; but the shot last filmed while the
    /// screen fades out (`fading_out`), whatever line plays, and once one of
    /// the pair jumps away (a node's script), the shot as it was for the
    /// rest of the line. TSL's `a_262imprison`: the reply that gives up the
    /// weapons fades out over a second and jumps the Exile to a cell; the
    /// silent entry after it, filmed afresh, turned round to the
    /// Handmaiden's back while the fade was still light.
    fn frame(
        &mut self,
        line: (u32, u64, bool),
        (heads, fading_out): ((Vec3, Vec3), bool),
        filmed: TalkShot,
    ) -> TalkShot {
        if let Some(framed) = self.framed.filter(|_| fading_out) {
            return framed.shot;
        }
        if let Some(framed) = self.framed.filter(|framed| framed.line == line)
            && (framed.jumped || framed.jumped_from(heads))
        {
            self.framed = Some(Framed {
                jumped: true,
                ..framed
            });
            return framed.shot;
        }
        self.framed = Some(Framed {
            line,
            heads,
            shot: filmed,
            jumped: false,
        });
        filmed
    }
}

impl Sides {
    /// The side sign for `pair` (A, B) in conversation `id` (S6): the side
    /// chosen for the pair before, or for the pair reversed the other one,
    /// which keeps the camera on the same side of the line between them
    /// (the 180° rule); else the side whose shots meet fewer walls
    /// (`blocked` by side sign, `blocked_lines`), side 2 on a tie,
    /// remembered in one of `PAIRS_KEPT` slots, the first overwritten once
    /// all are used. Another conversation starts afresh. Side 1 turns the
    /// shots by +30° and +90°, side 2 by −30° and −90°.
    fn side(&mut self, id: u32, pair: (SimId, SimId), blocked: impl Fn(f32) -> usize) -> f32 {
        let sign = |side: u8| if side == 1 { 1.0 } else { -1.0 };
        if self.id != Some(id) {
            *self = Sides {
                id: Some(id),
                ..Sides::default()
            };
        }
        let known = self.pairs.iter().find_map(|&(seen, side)| {
            if seen == pair {
                Some(side)
            } else if seen == (pair.1, pair.0) {
                Some(3 - side)
            } else {
                None
            }
        });
        if let Some(side) = known {
            return sign(side);
        }
        let side = if blocked(sign(1)) < blocked(sign(2)) {
            1
        } else {
            2
        };
        if self.pairs.len() < PAIRS_KEPT {
            self.pairs.push((pair, side));
        } else {
            self.pairs[0] = (pair, side);
        }
        sign(side)
    }
}

/// How many of the sight lines KOTOR tries for side `side` of the pair
/// whose heads are at `a` and `b` meet a wall (`walls`): the wide shot's to
/// their midpoint and to both heads, the over-the-shoulder shot of A's to
/// A's head, and of B's (the pair reversed, the other side) to B's.
fn blocked_lines(
    (a, b): (Vec3, Vec3),
    side: f32,
    (cam_h, tar_h): (f32, f32),
    walls: &dyn Fn(Vec3, Vec3) -> bool,
) -> usize {
    let eye = |angle, (x, y), side| dialog_shot(angle, x, y, side, 0.0, cam_h, tar_h).0;
    let wide = eye(ANGLE_WIDE, (a, b), side);
    let lines = [
        (wide, (a + b) / 2.0),
        (wide, a),
        (wide, b),
        (eye(ANGLE_SHOULDER, (a, b), side), a),
        (eye(ANGLE_SHOULDER, (b, a), -side), b),
    ];
    lines
        .into_iter()
        .filter(|&(from, to)| walls(from, to))
        .count()
}

/// Whether the level's walls (doors as drawn) stand on the sight line from
/// `eye` to `to` (game space, metres). The level holds no creatures, so
/// the line passes through bodies, as KOTOR's ignores the pair's.
fn blocked(view: &View, eye: Vec3, to: Vec3) -> bool {
    let hit = view
        .level
        .with_unremembered(view.doors.as_deref(), |world| {
            world.trace(
                eye.to_array(),
                to.to_array(),
                &Extents::default(),
                Contents::SOLID,
            )
        });
    hit.fraction < 1.0
}

/// KOTOR's dialog camera's eye and target (game space, metres) for angle
/// `angle`, A's and B's head points `a` and `b`, side `side` (±1), the
/// speaker's close-up pull-back, and the line's `CamHeightOffset`
/// (`cam_h`) and `TarHeightOffset` (`tar_h`); the exe's constants (S6).
/// rotZ(θ) turns about the vertical by θ·`side`, L is |A − B|:
/// - 1, the close-up of A: B levelled to A's height (B′); the target 0.2 m
///   from A toward B′, 0.04 m under A, lowered by 0.2·pull-back and raised
///   by `tar_h`; the eye (0.5 + pull-back) m behind it along
///   unit(rotZ(30°)(A − B′)), 0.04 m under A, raised by both offsets;
/// - 2, over B's shoulder at A: A lowered by 0.1·L and B by 0.05·L; the
///   target 30% of the way from B to A, raised by `tar_h`; the eye
///   0.8·v + 0.15·unit(v) behind it, v = rotZ(30°)(A − B) as lowered,
///   raised by `cam_h`;
/// - 3, the two side on: the target their midpoint lowered by 0.2·L and
///   raised by `tar_h`; the eye 1.5·rotZ(90°)(A − B) behind it, raised by
///   0.3·L and `cam_h`.
///
/// Any other angle is the close-up. A and B at one point film A close up
/// with no pull-back, B taken at A + (1.5, 1.5, 0.1).
fn dialog_shot(
    angle: u8,
    a: Vec3,
    b: Vec3,
    side: f32,
    pull_back: f32,
    cam_h: f32,
    tar_h: f32,
) -> (Vec3, Vec3) {
    let (angle, b, pull_back) = if a == b {
        (ANGLE_CLOSE, a + Vec3::new(1.5, 1.5, 0.1), 0.0)
    } else {
        (angle, b, pull_back)
    };
    let turn = |degrees: f32, v: Vec3| Quat::from_rotation_z((degrees * side).to_radians()) * v;
    let l = a.distance(b);
    match angle {
        ANGLE_SHOULDER => {
            let (a, b) = (a - Vec3::Z * 0.1 * l, b - Vec3::Z * 0.05 * l);
            let target = b + 0.3 * (a - b) + Vec3::Z * tar_h;
            let v = turn(30.0, a - b);
            let eye = target - (0.8 * v + 0.15 * v.normalize_or_zero()) + Vec3::Z * cam_h;
            (eye, target)
        }
        ANGLE_WIDE => {
            let target = (a + b) / 2.0 + Vec3::Z * (tar_h - 0.2 * l);
            let eye = target - 1.5 * turn(90.0, a - b) + Vec3::Z * (0.3 * l + cam_h);
            (eye, target)
        }
        _ => {
            let level = Vec3::new(b.x, b.y, a.z);
            let height = a.z - 0.04 + tar_h;
            let target =
                (a - 0.2 * (a - level).normalize_or_zero()).with_z(height - 0.2 * pull_back);
            let u = turn(30.0, a - level).normalize_or_zero();
            let eye = (target - (0.5 + pull_back) * u).with_z(height + cam_h);
            (eye, target)
        }
    }
}

/// The dialog camera's geometry (`dialog_shot`) against the exe's
/// formulas, A's head at (0, 0, 1.7) and B's at (2, 0, 1.7), side +1, so
/// L = 2 and A − B = (−2, 0, 0), to a millimetre:
/// - close-up: the target 0.2 m from A toward B and 0.04 m down,
///   (0.2, 0, 1.66); the eye 0.5 m behind it along
///   unit(rotZ(30°)(A − B)) = (−0.866, −0.5, 0): (0.6330, 0.25, 1.66);
/// - the same with a pull-back of 0.3 and offsets of 0.1 (camera) and 0.05
///   (target): the target 0.06 lower and 0.05 up, (0.2, 0, 1.65); the eye
///   0.8 m behind at 1.66 + 0.15: (0.8928, 0.4, 1.81);
/// - over the shoulder: A lowered to 1.5 and B to 1.6, the target 30% of
///   the way, (1.4, 0, 1.57); v = rotZ(30°)(−2, 0, −0.1) =
///   (−1.7321, −1, −0.1), |v| = 2.0025; the eye 0.8·v + 0.15·unit(v)
///   behind it: (2.9154, 0.8749, 1.6575);
/// - wide: the target the midpoint 0.4 m down, (1, 0, 1.3); the eye
///   1.5·rotZ(90°)(A − B) = (0, −3, 0) behind it and 0.6 m up: (1, 3, 1.9);
/// - the pair reversed on the other side: the same wide shot (the 180°
///   rule);
/// - A and B at one point, over the shoulder with a pull-back: the
///   close-up of A toward A + (1.5, 1.5, 0.1), no pull-back.
#[cfg(feature = "probes")]
pub fn shot_probes() -> sim::probe::Checks {
    let (a, b) = (Vec3::new(0.0, 0.0, 1.7), Vec3::new(2.0, 0.0, 1.7));
    let wide = (Vec3::new(1.0, 3.0, 1.9), Vec3::new(1.0, 0.0, 1.3));
    let cases = [
        (
            "dialog_close_up",
            dialog_shot(ANGLE_CLOSE, a, b, 1.0, 0.0, 0.0, 0.0),
            (Vec3::new(0.633_013, 0.25, 1.66), Vec3::new(0.2, 0.0, 1.66)),
        ),
        (
            "dialog_close_up_pull_back",
            dialog_shot(ANGLE_CLOSE, a, b, 1.0, 0.3, 0.1, 0.05),
            (Vec3::new(0.892_820, 0.4, 1.81), Vec3::new(0.2, 0.0, 1.65)),
        ),
        (
            "dialog_over_shoulder",
            dialog_shot(ANGLE_SHOULDER, a, b, 1.0, 0.0, 0.0, 0.0),
            (
                Vec3::new(2.915_383, 0.874_906, 1.657_491),
                Vec3::new(1.4, 0.0, 1.57),
            ),
        ),
        (
            "dialog_wide",
            dialog_shot(ANGLE_WIDE, a, b, 1.0, 0.0, 0.0, 0.0),
            wide,
        ),
        (
            "dialog_wide_reversed",
            dialog_shot(ANGLE_WIDE, b, a, -1.0, 0.0, 0.0, 0.0),
            wide,
        ),
        (
            "dialog_same_point",
            dialog_shot(ANGLE_SHOULDER, a, a, 1.0, 0.3, 0.0, 0.0),
            dialog_shot(
                ANGLE_CLOSE,
                a,
                a + Vec3::new(1.5, 1.5, 0.1),
                1.0,
                0.0,
                0.0,
                0.0,
            ),
        ),
    ];
    cases
        .into_iter()
        .map(|(name, (eye, target), (want_eye, want_target))| {
            let off = eye.distance(want_eye).max(target.distance(want_target));
            let detail =
                format!("eye {eye:.4}, target {target:.4} (want {want_eye:.4}, {want_target:.4})");
            (name, sim::probe::check(off < 0.001, detail))
        })
        .chain(rule_probes())
        .collect()
}

/// The dialog camera's rules (`DialogShot::set_up`, `kept`, `Sides::side`)
/// on a pair whose heads stand at (0, 0, 1.7) and (2, 0, 1.7), walls as
/// each case says:
/// - `side_tie`: no walls: side 2 (−1);
/// - `side_walls`: walls on every sight line from south of the pair (side
///   2's eyes): side 1 (+1);
/// - `side_reversed`: the pair reversed takes the other side, and the pair
///   again its own, whatever the walls say then;
/// - `side_slots`: five pairs: the fifth in the first slot, the second to
///   fourth kept; another conversation starts afresh;
/// - `keep_rules`: 5 and 4 keep the shot before and its pair, 3 after 3
///   keeps it; 3 after 1, 1 after 3 and nothing before keep none; a shot of
///   another conversation is not kept;
/// - `wall_close_up`: a wall on the sight line drops an over-the-shoulder
///   shot to the close-up with no pull-back;
/// - `pull_back_carries`: a line whose talk clip gives none carries the 0.3
///   before; one giving 0 resets it;
/// - `missing_camera`: a placed line naming camera 3 of the area is filmed
///   from it; one naming camera 9, which the area lacks, from the area's
///   origin looking straight down at 55 degrees; a line naming none has no
///   placed camera.
#[cfg(feature = "probes")]
fn rule_probes() -> sim::probe::Checks {
    let (a, b) = (Vec3::new(0.0, 0.0, 1.7), Vec3::new(2.0, 0.0, 1.7));
    let (pa, pb, pc) = (SimId(1), SimId(2), SimId(3));
    let open = |_: Vec3, _: Vec3| false;
    let none = |_: f32| 0;
    let start = |ms: u64, angle: u8, pull_back: Option<f32>| LineStart {
        line: (7, ms, false),
        angle,
        pair: (pa, pb),
        heads: (a, b),
        heights: (0.0, 0.0),
        pull_back,
    };
    let check = sim::probe::check;
    let mut sides = Sides::default();
    let tie = sides.side(7, (pa, pb), none);
    let south = |side: f32| blocked_lines((a, b), side, (0.0, 0.0), &|from: Vec3, _| from.y < 0.0);
    let walled = Sides::default().side(7, (pa, pb), south);
    let reversed = sides.side(7, (pb, pa), none);
    let again = sides.side(7, (pa, pb), |side| if side < 0.0 { 5 } else { 0 });
    let mut slots = Sides::default();
    for n in 1..=5 {
        slots.side(7, (SimId(n), SimId(10 + n)), none);
    }
    let kept_firsts: Vec<u32> = slots.pairs.iter().map(|(pair, _)| pair.0.0).collect();
    slots.side(8, (pa, pb), none);
    let afresh = slots.id == Some(8) && slots.pairs.len() == 1;
    let set_up = |start: &LineStart, before, walls: &dyn Fn(Vec3, Vec3) -> bool| {
        DialogShot::set_up(start, before, &mut Sides::default(), walls)
    };
    let close = set_up(&start(1, ANGLE_CLOSE, Some(0.3)), None, &open);
    let wide = set_up(&start(2, ANGLE_WIDE, None), Some(close), &open);
    let elsewhere = |angle| LineStart {
        pair: (pc, pa),
        ..start(3, angle, None)
    };
    let keeps = |angle, before: DialogShot| {
        let shot = set_up(&elsewhere(angle), Some(before), &open);
        shot == DialogShot {
            line: (7, 3, false),
            ..before
        }
    };
    let other = DialogShot {
        line: (9, 1, false),
        ..wide
    };
    let rules = [
        keeps(ANGLE_KEEP, close),
        keeps(ANGLE_NONE, close),
        keeps(ANGLE_WIDE, wide),
        kept(ANGLE_WIDE, Some(close)).is_none(),
        kept(ANGLE_CLOSE, Some(wide)).is_none(),
        kept(ANGLE_KEEP, None).is_none(),
        set_up(&elsewhere(ANGLE_KEEP), Some(other), &open).pair == (pc, pa),
    ];
    let walled_off = set_up(&start(4, ANGLE_SHOULDER, Some(0.3)), None, &|_, _| true);
    let close_up = dialog_shot(ANGLE_CLOSE, a, b, walled_off.side, 0.0, 0.0, 0.0);
    let carried = set_up(&start(5, ANGLE_CLOSE, None), Some(close), &open);
    let reset = set_up(&start(6, ANGLE_CLOSE, Some(0.0)), Some(carried), &open);
    let area = [PlacedCamera {
        id: 3,
        position: [1.0, 2.0, 0.0],
        orientation: [1.0, 0.0, 0.0, 0.0],
        pitch: 90.0,
        field_of_view: 40.0,
        height: 1.5,
    }];
    let talk = sim::script::dialogue::Conversation::default();
    let shot = |named| line_camera(&talk, named, &area).map(placed_shot);
    let (found, missing, unnamed) = (shot(Some(3)), shot(Some(9)), shot(None));
    let from = |shot: Option<TalkShot>, eye: [f32; 3], pitch: f32, fov: f32| {
        shot.is_some_and(|(at, [down, ..], wide)| {
            let off = (down - pitch).rem_euclid(360.0);
            at == eye && off.min(360.0 - off) < 0.001 && wide == fov
        })
    };
    vec![
        ("side_tie", check(tie == -1.0, format!("side {tie}"))),
        ("side_walls", check(walled == 1.0, format!("side {walled}"))),
        (
            "side_reversed",
            check(
                reversed == 1.0 && again == -1.0,
                format!("reversed {reversed}, again {again}"),
            ),
        ),
        (
            "side_slots",
            check(
                kept_firsts == [5, 2, 3, 4] && afresh,
                format!(
                    "slots' first bodies {kept_firsts:?}; another conversation afresh {afresh}"
                ),
            ),
        ),
        (
            "keep_rules",
            check(
                rules.iter().all(|ok| *ok),
                format!(
                    "5, 4, 3 after 3 kept; 3 after 1, 1 after 3, none before, another's not: {rules:?}"
                ),
            ),
        ),
        (
            "wall_close_up",
            check(
                walled_off.close && walled_off.film(a, b) == close_up,
                format!(
                    "close {}, filmed {:?} (close-up {close_up:?})",
                    walled_off.close,
                    walled_off.film(a, b)
                ),
            ),
        ),
        (
            "pull_back_carries",
            check(
                carried.pull_back == 0.3 && reset.pull_back == 0.0,
                format!("carried {}, reset {}", carried.pull_back, reset.pull_back),
            ),
        ),
        (
            "missing_camera",
            check(
                from(found, [1.0, 2.0, 1.5], 0.0, 40.0)
                    && from(missing, [0.0; 3], 90.0, DIALOG_FOV)
                    && unnamed.is_none(),
                format!("camera 3 {found:?}, camera 9 {missing:?}, none {unnamed:?}"),
            ),
        ),
        ("jump_holds_shot", jump_holds_shot((a, b))),
    ]
}

/// `jump_holds_shot`: a line follows its pair walking (0.1 m a frame), but
/// once one of them jumps away (4 m) it keeps the shot it last filmed for
/// the rest of the line, the pair walking on included; the next line films
/// afresh, unless the screen fades out, when the shot last filmed holds
/// over the next line (one of the pair jumped away) until the fade is gone.
#[cfg(feature = "probes")]
fn jump_holds_shot((a, b): (Vec3, Vec3)) -> Result<String, String> {
    let line = |ms| (7, ms, false);
    let shot = |n: f32| ([n, 0.0, 0.0], [0.0; 3], DIALOG_FOV);
    let (step, away) = (Vec3::new(0.0, 0.1, 0.0), Vec3::new(4.0, 0.0, 0.0));
    let mut sides = Sides::default();
    let filmed = [
        sides.frame(line(1), ((a, b), false), shot(1.0)),
        sides.frame(line(1), ((a + step, b), false), shot(2.0)),
        sides.frame(line(1), ((a + step, b + away), false), shot(3.0)),
        sides.frame(line(1), ((a + step * 2.0, b), false), shot(4.0)),
        sides.frame(line(2), ((a, b), false), shot(5.0)),
        sides.frame(line(3), ((a, b + away), true), shot(6.0)),
        sides.frame(line(3), ((a, b + away), false), shot(7.0)),
    ]
    .map(|(eye, ..)| eye[0]);
    sim::probe::check(
        filmed == [1.0, 2.0, 2.0, 2.0, 5.0, 5.0, 7.0],
        format!("filmed {filmed:?} (want [1, 2, 2, 2, 5, 5, 7])"),
    )
}

/// Where KOTOR's camera films a line of angle 6 whose `CameraID` the area
/// lacks (Q-0230): the area's origin at 55 degrees [likely]; its
/// orientation unturned with no pitch, looking straight down [verify].
const MISSING_CAMERA: PlacedCamera = PlacedCamera {
    id: 0,
    position: [0.0; 3],
    orientation: [1.0, 0.0, 0.0, 0.0],
    pitch: 0.0,
    field_of_view: DIALOG_FOV,
    height: 0.0,
};

/// The placed camera a conversation shows its line from: the one a script
/// cut to, if the area has it (none leaves the line to the dialog camera
/// [verify]), else the one its line `named` (its `CameraID` where its angle
/// is 6), `MISSING_CAMERA` where the area lacks it.
fn line_camera<'a>(
    talk: &sim::script::dialogue::Conversation,
    named: Option<i32>,
    placed: &'a [PlacedCamera],
) -> Option<&'a PlacedCamera> {
    let find = |id: i32| placed.iter().find(|camera| camera.id == id);
    match talk.camera {
        0 => named.map(|id| find(id).unwrap_or(&MISSING_CAMERA)),
        cut => find(cut),
    }
}

/// The shot a conversation's camera model gives its line at `ms`: the
/// model stands at the area's origin (reone), and the camera on its
/// `camerahook` as the line's `CameraAnimation` clip has moved it since the
/// line that began the clip showed (`Conversation::clip_from_ms`: a line
/// carrying it on, `sim::script::camera_cue`, films on from there), held
/// at the clip's end; it looks down
/// the hook's own −z. Its field of view is the line's `CamFieldOfView`,
/// else 55 degrees (Q-0141); it may roll. None without a clip (a line with
/// no animation, or one its model lacks): the line then has an ordinary
/// shot, as KOTOR's does.
fn animated_shot(
    level: &sim::Level,
    talk: &sim::script::dialogue::Conversation,
    models: &BTreeMap<String, Arc<ModelIr>>,
    ms: f64,
) -> Option<TalkShot> {
    let dlg = level.scripts()?.dialogue(&talk.dialog)?;
    let model = models.get(&dlg.camera_model.to_ascii_lowercase())?;
    let node = dlg.entries.get(talk.entry as usize)?;
    let (name, _) = sim::script::camera_cue(node.camera_animation)?;
    let clip = model.animation(&name)?;
    let hook = model.node_index(hooks::CAMERA_HOOK)?;
    let seconds = ((ms - talk.clip_from_ms as f64) / 1000.0).max(0.0) as f32;
    let posed = posed_node(
        model,
        (clip, model.animation_scale),
        hook,
        seconds.min(clip.length),
    );
    let (_, turn, eye) = posed.to_scale_rotation_translation();
    let fov = if node.camera_fov > 0.0 {
        node.camera_fov
    } else {
        DIALOG_FOV
    };
    Some((
        eye.to_array(),
        angles_of(turn * Vec3::NEG_Z, turn * Vec3::Y),
        fov,
    ))
}

/// The Quake angles (pitch, yaw, roll) of a camera looking along `forward`
/// with `up` its top: a roll turns the level camera's up toward its right.
fn angles_of(forward: Vec3, up: Vec3) -> [f32; 3] {
    let mut angles = angles::look_angles(forward.to_array());
    let (_, right, level_up) = sim::math::angle_vectors(angles);
    angles[2] = up
        .dot(Vec3::from_array(right))
        .atan2(up.dot(Vec3::from_array(level_up)))
        .to_degrees();
    angles
}

/// Node `at` of `model` in the model's space as `clip` poses it at
/// `seconds`, its position keys times `scale` (`asset_odyssey::anim::posed`).
fn posed_node(
    model: &ModelIr,
    (clip, scale): (&AnimationIr, f32),
    at: usize,
    seconds: f32,
) -> Mat4 {
    let bound = clip.bind(model);
    crate::scene::to_mat4(&asset_odyssey::anim::posed(
        model,
        (clip, &bound),
        scale,
        at,
        seconds,
    ))
}

/// Puts the participants of the staged conversation `seat`'s screen shows
/// on their marks (reone's stunt mode): for each, its line's clip (its
/// `AnimList` entry, else the camera's) of its stunt model, at the time
/// since the line showed, held at the clip's end, played at scale 1 as
/// reone plays stunts. A body whose nodes the clip names stands with its
/// root where the stunt model's `cutscenedummy` stands, and the clip poses
/// its limbs; any other body (JA's own model) is turned and moved there as
/// drawn, a KOTOR model facing its +Y. A placeable (a cutscene's screens and
/// ships) is its model as the scene placed it, posed the same way. A
/// character's clip's own events passed since the last frame are heard as
/// a script's clip's are (`clip_events`), returned.
fn stage_stunts(
    view: &View,
    ms: f64,
    scene: &crate::viewer::LoadedScene,
    transforms: &mut Query<&mut Transform>,
    mut staged_models: Option<&mut crate::scene::StagedModels>,
) -> Vec<(SimId, crate::clip_events::Heard)> {
    let mut heard = Vec::new();
    let Some(latest) = view.history.last() else {
        return heard;
    };
    let Some(talk) = talk_shown(view, view.cast.seat) else {
        return heard;
    };
    let Some(dlg) = view
        .level
        .scripts()
        .and_then(|scripts| scripts.dialogue(&talk.dialog))
    else {
        return heard;
    };
    let Some(line) = dlg
        .entries
        .get(talk.entry as usize)
        .filter(|_| dlg.staged())
    else {
        return heard;
    };
    let objects = Instances::in_snapshot(&view.level, latest);
    let seconds = ((ms - talk.shown_ms as f64) / 1000.0).max(0.0) as f32;
    let shown = (talk.dialog.as_str(), talk.entry, talk.shown_ms);
    for (tag, stunt) in &dlg.stunts {
        let id = sim::script::dialogue::participant(
            tag,
            (SimId(talk.owner.0), SimId(talk.pc.0)),
            |tag| cast::tagged(latest, &objects, tag),
        );
        let clip_of = |stunt: String, name: String, model: &ModelIr| {
            view.stunt_clips
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry((stunt, name.clone()))
                .or_insert_with(|| model.animation(&name).cloned().map(Arc::new))
                .clone()
        };
        let stunt_name = stunt.to_ascii_lowercase();
        let own_index = if stunt_name.is_empty() {
            id.and_then(|id| view.cast.drawn_body(id)?.kotor.map(|(index, _)| index))
                .or_else(|| {
                    objects
                        .placements()
                        .find(|(_, o)| o.tag.eq_ignore_ascii_case(tag))
                        .and_then(|(number, _)| scene.instance_models.get(&number).copied())
                })
        } else {
            None
        };
        let resolved: Option<(String, &ModelIr)> = if stunt_name.is_empty() {
            own_index
                .and_then(|index| scene.models.get(index))
                .map(|placed| (placed.ir.name.to_ascii_lowercase(), &placed.ir))
        } else {
            scene
                .cutscene_models
                .get(&stunt_name)
                .map(|model| (stunt_name, model.as_ref()))
        };
        let Some((
            StuntMark {
                clip,
                at_clip,
                place,
                turn,
            },
            source,
        )) = resolved.and_then(|(key, model)| {
            stunt_mark(&key, model, line, tag, clip_of, seconds).map(|mark| (mark, model))
        })
        else {
            continue;
        };
        let mark = (place, turn, &clip, at_clip);
        let body = id.and_then(|id| {
            Some((
                view.cast.drawn_body(id)?,
                cast::blended(&view.history, id, ms)?,
            ))
        });
        if let Some(id) = id {
            let from = view.stunts_heard.from(tag, shown, (ms, at_clip));
            heard.extend(
                crate::model_fx::passed(&clip, from, at_clip)
                    .filter_map(crate::clip_events::Heard::of)
                    .map(|event| (id, event)),
            );
        }
        let Some((body, at)) = body else {
            // Not a character: a placeable the scene drew.
            let placeable = objects
                .placements()
                .find(|(_, o)| o.tag.eq_ignore_ascii_case(tag))
                .and_then(|(number, _)| scene.instance_models.get(&number))
                .and_then(|&index| {
                    let (root, nodes) = view.models.get(index)?.as_ref()?;
                    Some((index, scene.models.get(index)?, *root, nodes.as_slice()))
                });
            if let Some((index, placed, root, nodes)) = placeable {
                let moved = on_mark((placed, root, nodes), mark, transforms)
                    || match transforms.get_mut(root) {
                        Ok(mut t) => {
                            *t = Transform::from_translation(place).with_rotation(turn);
                            true
                        }
                        Err(_) => false,
                    };
                if moved && let Some(staged_models) = &mut staged_models {
                    staged_models.0.insert(index);
                }
            }
            continue;
        };
        let staged = body.kotor.is_some_and(|(index, nodes)| {
            let head = crate::face::hung_head(&scene.models, index).and_then(|head| {
                let (_, nodes) = view.models.get(head)?.as_ref()?;
                Some((scene.models.get(head)?, nodes.as_slice()))
            });
            scene.models.get(index).is_some_and(|placed| {
                let staged = on_mark((placed, body.root, nodes), mark, transforms);
                if staged && let Some(head) = head {
                    let held =
                        stunt_head_clip(&view.stunt_head_clips, (&clip, source), head.0, || {
                            scene
                                .creature_views
                                .iter()
                                .find(|c| c.body == index)
                                .and_then(|c| c.head_rigid.lids)
                        });
                    let clip = held.as_ref().unwrap_or(&clip);
                    face_on_mark(head, (place, turn, clip, at_clip), transforms);
                }
                staged
            })
        });
        match (staged, body.yaw) {
            (true, _) | (false, None) => {}
            (false, Some(yaw)) => {
                let soles = cast::soles(at.origin);
                let facing = turn * Vec3::Y;
                let delta = Quat::from_rotation_z(facing.y.atan2(facing.x) - yaw.to_radians());
                if let Ok(mut t) = transforms.get_mut(body.root) {
                    t.translation = place + delta * (t.translation - soles);
                    t.rotation = delta * t.rotation;
                }
            }
        }
    }
    heard
}

/// The staged line `seat`'s screen shows (`stage_stunts`): its
/// conversation, its entry and when it showed.
fn staged_line(view: &View) -> Option<(String, u32, u64)> {
    let talk = talk_shown(view, view.cast.seat)?;
    let dlg = view.level.scripts()?.dialogue(&talk.dialog)?;
    dlg.staged()
        .then(|| (talk.dialog.clone(), talk.entry, talk.shown_ms))
}

/// Where a staged line's stunt stands: its clip, the time into it, and its
/// `cutscenedummy`'s place and turn.
struct StuntMark {
    clip: Arc<AnimationIr>,
    at_clip: f32,
    place: Vec3,
    turn: Quat,
}

/// The mark of participant `tag`'s stunt (`stunt`, `model`) for `line`,
/// `seconds` after it showed: its line's clip (its `AnimList` entry, else the
/// camera's, by `clip_of`: the stunt's name, the clip's, its model), held at
/// its end, played at scale 1 as reone plays stunts.
fn stunt_mark(
    stunt: &str,
    model: &ModelIr,
    line: &fmt_odyssey::dlg::Node,
    tag: &str,
    clip_of: impl FnOnce(String, String, &ModelIr) -> Option<Arc<AnimationIr>>,
    seconds: f32,
) -> Option<StuntMark> {
    let name = sim::script::dialogue::stunt_clip(line, tag)?;
    let clip = clip_of(stunt.to_string(), name, model)?;
    let dummy = model.node_index(hooks::CUTSCENE_DUMMY)?;
    let at_clip = seconds.min(clip.length);
    let (_, turn, place) =
        posed_node(model, (&clip, 1.0), dummy, at_clip).to_scale_rotation_translation();
    Some(StuntMark {
        clip,
        at_clip,
        place,
        turn,
    })
}

/// Where the view draws the participants of `talk`'s staged line at `ms`
/// (`stage_stunts`): each one the scene names, by its stunt model of
/// `models` (or `own` when the stunt entry leaves its model empty, meaning the
/// participant's own model), on its mark (game space, metres; its soles).
/// None where the line is not staged.
pub fn staged_places(
    level: &sim::Level,
    snapshot: &Snapshot,
    talk: &sim::script::dialogue::Conversation,
    models: &BTreeMap<String, Arc<ModelIr>>,
    mut own: impl FnMut(SimId) -> Option<Arc<ModelIr>>,
    ms: f64,
) -> Vec<(SimId, Vec3)> {
    let Some(dlg) = level
        .scripts()
        .and_then(|scripts| scripts.dialogue(&talk.dialog))
    else {
        return Vec::new();
    };
    let Some(line) = dlg
        .entries
        .get(talk.entry as usize)
        .filter(|_| dlg.staged())
    else {
        return Vec::new();
    };
    let objects = Instances::in_snapshot(level, snapshot);
    let seconds = ((ms - talk.shown_ms as f64) / 1000.0).max(0.0) as f32;
    let clip_of = |_, name: String, model: &ModelIr| model.animation(&name).cloned().map(Arc::new);
    dlg.stunts
        .iter()
        .filter_map(|(tag, stunt)| {
            let id = sim::script::dialogue::participant(
                tag,
                (SimId(talk.owner.0), SimId(talk.pc.0)),
                |tag| cast::tagged(snapshot, &objects, tag),
            )?;
            let stunt_name = stunt.to_ascii_lowercase();
            let owned;
            let model = if stunt_name.is_empty() {
                owned = own(id)?;
                owned.as_ref()
            } else {
                models.get(&stunt_name)?.as_ref()
            };
            let mark = stunt_mark(&stunt_name, model, line, tag, clip_of, seconds)?;
            Some((id, mark.place))
        })
        .collect()
}

/// The stunts' hearing probes (`kjk sim probes --only "stunt events"`): a line's clip is
/// heard from its start, then from where it was last heard; a line under
/// way when stunts were first staged, from where it is.
#[cfg(feature = "probes")]
pub fn stunt_heard_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let heard = StuntsHeard::default();
    let late = heard.from("carth", ("m01aa_c01", 3, 500), (1000.0, 0.5));
    let next = heard.from("carth", ("m01aa_c01", 4, 2000), (2100.0, 0.1));
    let on = heard.from("carth", ("m01aa_c01", 4, 2000), (2200.0, 0.2));
    let other = heard.from("trask", ("m01aa_c01", 4, 2000), (2200.0, 0.2));
    vec![(
        "a stunt clip heard from where it was last heard",
        check(
            late == 0.5 && next == 0.0 && on == 0.1 && other == 0.0,
            format!("under way {late}, next line {next}, then {on}, another {other}"),
        ),
    )]
}

/// A staged line as shown: its conversation, entry and when it showed.
type ShownLine<'a> = (&'a str, u32, u64);

/// How far into its stunt clip each participant (by tag) was heard, and of
/// which line; and when (view ms) stunts were first staged.
#[derive(Default)]
struct StuntsHeard(std::sync::Mutex<HeardSoFar>);

#[derive(Default)]
struct HeardSoFar {
    at: BTreeMap<String, ((String, u32, u64), f32)>,
    first: Option<f64>,
}

impl StuntsHeard {
    /// Where `tag`'s clip is heard from, now at `at` seconds into it at
    /// `ms` (view ms) of line `shown`: where it was last heard, else from
    /// the start of a line shown since stunts were first staged (a line
    /// already under way then, a save loaded mid-line, from now).
    fn from(&self, tag: &str, (dialog, entry, since): ShownLine, (ms, at): (f64, f32)) -> f32 {
        let mut heard = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let first = *heard.first.get_or_insert(ms);
        let line = ((dialog.to_string(), entry, since), at);
        let was = heard.at.insert(tag.to_ascii_lowercase(), line);
        match was {
            Some(((d, e, s), was)) if d == dialog && e == entry && s == since => was.min(at),
            _ if since as f64 >= first => 0.0,
            _ => at,
        }
    }
}

/// A drawn model (`placed`, its root and node entities) on a stunt mark:
/// its root at `place` turned by `turn`, and `clip` at `at` seconds on the
/// nodes it names, at scale 1; its own `cutscenedummy` left at rest (the
/// root stands on the mark already). False, and nothing moved, when the
/// clip names none of its nodes.
fn on_mark(
    (placed, root, nodes): (&crate::viewer::Placed, Entity, &[Entity]),
    (place, turn, clip, at): (Vec3, Quat, &Arc<AnimationIr>, f32),
    transforms: &mut Query<&mut Transform>,
) -> bool {
    let Some(animator) = crate::scene::animator(placed, clip, nodes) else {
        return false;
    };
    if let Ok(mut t) = transforms.get_mut(root) {
        *t = Transform::from_translation(place).with_rotation(turn);
    }
    animator.at_scale(1.0).pose(at, transforms);
    let own_dummy = placed
        .ir
        .node_index(hooks::CUTSCENE_DUMMY)
        .and_then(|n| Some((*nodes.get(n)?, &placed.ir.nodes[n])));
    if let Some((entity, rest)) = own_dummy
        && let Ok(mut t) = transforms.get_mut(entity)
    {
        let [x, y, z, w] = rest.rotation;
        *t = Transform::from_translation(Vec3::from_array(rest.translation))
            .with_rotation(Quat::from_xyzw(x, y, z, w));
    }
    true
}

/// The stunt clip `clip` of the stunt model `source`, as the hung head `head`
/// plays it. Rigid nodes of the head that the clip keys only at `source`'s
/// rest are held at the head's own rest
/// (`asset_odyssey::anim::clip_holding_rigid_rest`), as `Face::new` holds
/// them for the body's own clips. Returns `None` when the head plays the
/// clip as it is. The answer is worked out once for each stunt model, clip
/// and head, and kept in `cache`.
fn stunt_head_clip(
    cache: &std::sync::Mutex<StuntHeadClips>,
    (clip, source): (&Arc<AnimationIr>, &ModelIr),
    head: &crate::viewer::Placed,
    lids: impl FnOnce() -> Option<crate::model_file::LidGain>,
) -> Option<Arc<AnimationIr>> {
    let key = (
        source.name.to_ascii_lowercase(),
        clip.name.clone(),
        head.ir.name.to_ascii_lowercase(),
    );
    cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(key)
        .or_insert_with(|| {
            let turns = asset_odyssey::anim::rigid_rest_turns(&head.ir, source);
            let held = asset_odyssey::anim::clip_holding_rigid_rest(clip, &turns).map(Arc::new);
            let result = crate::model_file::lids(held.as_ref().unwrap_or(clip), &head.ir, lids());
            (!Arc::ptr_eq(&result, clip)).then_some(result)
        })
        .clone()
}

/// The stunt clip a body plays on its mark (`on_mark`), on the face of the
/// head hung on it (`face`): its eyelids shut while the stunt sleeps.
fn face_on_mark(
    (head, nodes): (&crate::viewer::Placed, &[Entity]),
    (_, _, clip, at): (Vec3, Quat, &Arc<AnimationIr>, f32),
    transforms: &mut Query<&mut Transform>,
) {
    if let Some(animator) = crate::scene::animator(head, clip, nodes) {
        animator.at_scale(1.0).pose(at, transforms);
    }
}

/// A placed camera's shot: at its position raised by its height, turned by
/// its orientation after a tip about its own x axis by its pitch (0 looks
/// straight down, 90 level along its y). Its field of view is the
/// vertical one; none set keeps the play camera's.
fn placed_shot(camera: &PlacedCamera) -> TalkShot {
    let [w, x, y, z] = camera.orientation;
    let pitch = camera.pitch.to_radians();
    let forward =
        Quat::from_xyzw(x, y, z, w).normalize() * Vec3::new(0.0, pitch.sin(), -pitch.cos());
    let eye = Vec3::from_array(camera.position) + Vec3::Z * camera.height;
    let fov = if camera.field_of_view > 0.0 {
        camera.field_of_view
    } else {
        FOV_DEGREES
    };
    (eye.to_array(), angles::look_angles(forward.to_array()), fov)
}

/// The camera where the view has it: the `photo` camera's shot while photo
/// mode is on, a conversation's `talk` shot while the player is in one,
/// else its mode's (`first`, the eye and view angles, for `First`), unless
/// a `camera` command took it. The shot taken, and the line aimed along.
#[allow(clippy::too_many_arguments)]
fn place_camera(
    view: &View,
    (photo, talk, first, watching): (Option<TalkShot>, Option<TalkShot>, Option<EyeShot>, bool),
    (soles, fov, shaken): (Vec3, f32, [f32; 2]),
    (mod_pose, clock_secs, rig_shot, eye_m, ends): (
        Option<crate::view_mods::ModCameraPose>,
        f32,
        Option<session::mod_hooks::CameraShot>,
        [f32; 3],
        GlideEnds,
    ),
    origin: Option<&crate::scene::RenderOrigin>,
    wall_trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
    transforms: &mut Query<&mut Transform>,
    cameras: &mut Query<(Entity, &mut Projection), SceneCamera>,
) -> (Option<TalkShot>, Option<sim::target::Look>, bool) {
    if view.fixed && photo.is_none() {
        return (None, None, false);
    }
    // Free of the character (`View::loose`), the camera aims along its own
    // line however far it is turned around it.
    // Locked on, it aims along its own line too: it is turned round the
    // character only by the lock's give (`lock_on::LockOn::orbit`).
    let orbit = if view.loose || view.locked {
        [0.0; 2]
    } else {
        view.orbit
    };
    let (base_shot, base_aim) = camera_shot(
        (&view.camera, orbit, view.camera_mode),
        (photo, talk, first),
        (soles, fov),
    );
    // Photo mode, a conversation, a script's camera and watching another
    // player keep their own shot. So does the first-person view, which
    // hides the own body. A pause does not stop the rig.
    let rig_blocked =
        photo.is_some() || talk.is_some() || view.fixed || watching || first.is_some();
    let (shot, aim, mod_active) = match rig_shot {
        Some(rig) if !rig_blocked => session::view_rig::apply_rig_camera(
            (base_shot, base_aim),
            rig,
            eye_m,
            false,
            wall_trace,
        ),
        _ => crate::view_mods::apply_mod_camera(
            base_shot,
            base_aim,
            mod_pose,
            (photo.is_some(), talk.is_some(), view.fixed, watching),
            clock_secs,
            wall_trace,
        ),
    };
    // Gliding into the own eyes or out of them (`ViewGlide`): the camera
    // stands part of the way from where the glide began to where it is
    // headed: the eyes (`eyes`), the shot of the view in use as it settles
    // onto the eyes, or out of them the third-person camera's, which keeps
    // following the character in first person too.
    let gliding = photo.is_none() && talk.is_none() && !view.fixed && !watching && !view.rigged;
    let shot = match view.view_glide {
        Some(glide) if gliding => match glide.from {
            Some(from) => {
                let to = match glide.toward {
                    Toward::Eyes => ends.eyes,
                    Toward::Settle => shot,
                    Toward::Out if view.camera_mode == CameraMode::First => {
                        camera_shot(
                            (&view.camera, orbit, CameraMode::Third),
                            (None, None, None),
                            (soles, ends.third_fov),
                        )
                        .0
                    }
                    Toward::Out => shot,
                };
                let mut shot = glide.blend(from, to);
                match glide.toward {
                    Toward::Eyes => {
                        for head in ends.heads {
                            shot.0 = short_of_head(shot.0, from.0, head);
                        }
                    }
                    Toward::Out if first.is_some() => {
                        shot.0 = kept_at_head(shot.0, &ends.heads);
                    }
                    Toward::Out => {
                        for head in ends.heads {
                            shot.0 = clear_of_head(shot.0, from.0, to.0, head);
                        }
                    }
                    Toward::Settle => {}
                }
                shot
            }
            None => shot,
        },
        _ => shot,
    };
    let (location, angles, fov) = shot;
    let own_eyes = photo.is_none() && talk.is_none() && first.is_some();
    // A screen shake turns the camera, not where it aims, and not the
    // photo camera.
    let shaken = if photo.is_some() { [0.0; 2] } else { shaken };
    let angles = [angles[0] + shaken[0], angles[1] + shaken[1], angles[2]];
    let rotation = game_to_bevy();
    for (entity, mut projection) in cameras.iter_mut() {
        if let Ok(mut transform) = transforms.get_mut(entity) {
            let (forward, _, up) = sim::math::angle_vectors(angles);
            *transform = Transform::from_translation(crate::scene::to_bevy_world(
                Vec3::from_array(location),
                origin,
            ))
            .looking_to(
                rotation * Vec3::from_array(forward),
                rotation * Vec3::from_array(up),
            );
        }
        if let Projection::Perspective(perspective) = &mut *projection {
            perspective.fov = fov.to_radians();
            // Through the own eyes the view starts farther out, so an arm
            // swinging past the eye is not drawn across the screen.
            perspective.near = if own_eyes {
                view.first.near()
            } else {
                crate::scene::view_clip().near
            };
        }
    }
    (Some(shot), aim, mod_active)
}

/// The view angles `view` (degrees: pitch down, yaw left, roll) with the
/// head turned by the free look's `orbit` (degrees: yaw left, pitch down).
/// The pitch stays within the sim's own limits.
fn looked_around(view: [f32; 3], [yaw, pitch]: [f32; 2]) -> [f32; 3] {
    [(view[0] + pitch).clamp(-89.0, 89.0), view[1] + yaw, view[2]]
}

/// The half size of the first-person eye's box against the walls (units)
/// for a view that starts `near` metres from the eye. The corners of the
/// near plane stand about 1.7 times as far from the eye as its middle,
/// across a wide screen with the view widened for a blade. The box keeps
/// the eye at least that far from a wall, and never nearer than the third
/// person camera's 4 units.
fn first_person_box(near: f32) -> f32 {
    (near * 1.9 / UNIT).max(CAMERA_BOX)
}

/// How wide the camera sees (degrees up and down) before the screen's own
/// effects widen it: by the framing the camera had this frame, which narrows
/// while the watched character aims, or by the options' framing before the
/// camera first moved.
fn framed_fov(camera: &ThirdPerson, tune: &crate::camera_tune::CameraTune) -> f32 {
    let framing = if camera.started {
        camera.framing
    } else {
        tune.framing
    };
    framing.vertical_fov(FOV_DEGREES)
}

/// Where `--camera side` stands, from `KJK_SIDE_CAM="yaw,distance,height,
/// pitch,fov"`: the yaw in degrees around the player from the side, the
/// distance and the height above the player's soles in metres, the pitch
/// and the field of view in degrees. The camera still follows the player.
/// It is a recording aid, so that a robe can be watched from behind.
fn side_camera() -> Option<[f32; 5]> {
    static SIDE: std::sync::OnceLock<Option<[f32; 5]>> = std::sync::OnceLock::new();
    *SIDE.get_or_init(|| {
        let given: Vec<f32> = std::env::var("KJK_SIDE_CAM")
            .ok()?
            .split(',')
            .filter_map(|word| word.trim().parse().ok())
            .collect();
        given.try_into().ok()
    })
}

/// With `KJK_SIDE_CAM_FOE` set, the soles of the living character nearest
/// the watched one (`me` at `origin`), a foe or a party member, whom the
/// fixed cameras (side, arc and flank) then follow instead. It is a
/// recording aid, so that a foe's robe can be watched close while the main
/// character casts at it.
fn side_camera_on_foe(
    history: &[Arc<Snapshot>],
    ms: f64,
    (me, origin): (Option<SimId>, [f32; 3]),
) -> Option<Vec3> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("KJK_SIDE_CAM_FOE").is_some()) {
        return None;
    }
    let newest = history.last()?;
    let apart = |at: [f32; 3]| {
        let d: [f32; 3] = std::array::from_fn(|i| at[i] - origin[i]);
        sim::math::dot(d, d)
    };
    let foe = (newest.entities.iter())
        .filter(|e| e.fighter.is_some() && Some(e.id) != me)
        .filter_map(|e| cast::blended(history, e.id, ms).filter(|b| b.alive))
        .min_by(|a, b| apart(a.origin).total_cmp(&apart(b.origin)))?;
    Some(cast::soles(foe.origin))
}

/// Where the camera stands, how it is turned and how wide it sees (degrees
/// up and down, `fov` unless a conversation's shot says otherwise), and the
/// line the player aims along from it. The `photo` camera's shot comes
/// first, and aims at nothing. A conversation's `talk` shot comes next. In
/// first person the camera stands at the eyes (`first`). In third person it
/// stands where the follow camera (`camera`) put it. The other modes stand
/// at a fixed place by the body's `soles`.
fn camera_shot(
    (camera, orbit, mode): (&ThirdPerson, [f32; 2], CameraMode),
    (photo, talk, first): (Option<TalkShot>, Option<TalkShot>, Option<EyeShot>),
    (soles, fov): (Vec3, f32),
) -> (TalkShot, Option<sim::target::Look>) {
    if let Some(photo) = photo {
        return (photo, None);
    }
    let mut aim = None;
    let shot = match (talk, first, mode) {
        (Some(talking), ..) => talking,
        (None, Some((eye, angles)), _) => {
            // Looking around (free look), the eye aims at nothing: the
            // attacks go where the character faces.
            if orbit == [0.0; 2] {
                aim = Some(sim::target::Look {
                    from: eye,
                    forward: sim::math::angle_vectors(angles).0,
                });
            }
            (eye, angles, fov)
        }
        (None, None, CameraMode::Third | CameraMode::First) => {
            let angles = camera.looking();
            let from = camera.shown.map(|x| x * UNIT);
            // Turned around the character, the camera aims at nothing:
            // the attacks go where the character faces.
            if camera.started && orbit == [0.0; 2] {
                aim = Some(sim::target::Look {
                    from,
                    forward: sim::math::angle_vectors(angles).0,
                });
            }
            (from, angles, fov)
        }
        (None, None, CameraMode::Side(distance)) => match side_camera() {
            Some([yaw, away, height, pitch, fov]) => {
                let turn = yaw.to_radians();
                (
                    [
                        soles.x + away * turn.cos(),
                        soles.y + away * turn.sin(),
                        soles.z + height,
                    ],
                    [pitch, yaw + 180.0, 0.0],
                    fov,
                )
            }
            None => (
                [soles.x + distance, soles.y, soles.z + 1.5],
                [14.0, 180.0, 0.0],
                fov,
            ),
        },
        (None, None, CameraMode::Arc(distance)) => {
            ([soles.x + distance, soles.y, 1.1], [4.0, 180.0, 0.0], fov)
        }
        (None, None, CameraMode::Flank(distance)) => {
            let yaw = camera.looking()[1];
            let (forward, right, _) = sim::math::angle_vectors([0.0, yaw, 0.0]);
            let at = |i: usize| soles[i] + forward[i] * 0.7 + right[i] * distance;
            ([at(0), at(1), soles.z + 1.4], [10.0, yaw + 90.0, 0.0], fov)
        }
    };
    (shot, aim)
}
