//! Lock-on: the camera kept on one enemy, as in a third-person action game
//! (owner, 2026-12-05).
//!
//! The Lock-On key (the middle mouse button and the right stick's click by
//! default) locks the camera onto the enemy nearest the middle of the
//! screen. Pressing it again lets go. While locked on:
//!
//! - The camera follows the enemy, so the player never has to turn it. The
//!   camera turns toward the enemy with some give (`camera_follow`,
//!   `follow`): the enemy may drift a few degrees off the middle of the
//!   screen before the camera catches up, and it drifts back slowly. The mouse and the right stick do not turn the view, and the
//!   camera's orbit key does nothing (`camera_tune::steer`).
//! - The character always faces the enemy squarely, whatever Always Face
//!   Forward says, so its blows land: the view's yaw is the way from the
//!   character to the lock point, and the camera turns round the
//!   character by the difference to its own yaw (`LockOn::orbit`).
//! - The enemy has the interaction reticle, in the style of the Reticle
//!   option "Lock-on reticle style", whatever "Interaction reticle on
//!   enemies" says (`target_view::project`). The crosshair and the
//!   blaster's reticle are hidden, whatever the Reticle page says
//!   (`target_view::target`).
//! - Swap to previous and next interaction (and the mouse wheel) step to
//!   the enemy to the left or the right, as the interaction stepping does.
//!   Only enemies are stepped to: doors, containers and friendly
//!   characters are not. A flick of the right stick steps to the enemy
//!   that lies that way on the screen from the one locked onto (`flicked`).
//!
//! A large creature (`LARGE_M` tall or taller) has four lock points: its
//! head, its torso, and its left and right legs. Each is stepped to on its
//! own. Every other enemy has its torso alone (`points`).
//!
//! When the enemy dies or can no longer be targeted, the lock goes to the
//! nearest other enemy in range and in sight (`next_enemy`), and lets go
//! with none. It lets go by itself when the enemy stands more than `BREAK_SHARE` times `MAX_LOCK_M`
//! away, or when no line of sight reaches it for `UNSEEN_MS`. A blaster in
//! hand lets go too, and cannot lock on. A conversation, a movie, a new
//! area or a loaded save lets go.
//!
//! Locking on with no enemy in reach turns the camera back behind the
//! character, level, as the character faces (`recentre`).

use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use console::{DumpDue, DumpFacts};
use sim::module::ObjectKind;
use sim::target::Candidate;

use kjk_game::hud_api::{
    ActionLockState, ActionPickState, ActionWheelState, Actions, Aim, CameraSteered, Hands,
    KeyAction as Action, LookTurn, Orbit, OwnSeat, PadSampled, PhotoMode, Picked, PresentedDoors,
    PresentedSnapshot, ReplyInput, SceneCamera, SceneSwap, Showing, Turning, Ui, game_to_bevy,
    input_busy, turn_ms, wheel_turned,
};

/// The farthest an enemy can be locked onto, in metres.
pub(crate) const MAX_LOCK_M: f32 = 25.0;

/// The lock lets go once the enemy stands farther away than this many times
/// `MAX_LOCK_M`. The margin keeps an enemy at the edge of the range from
/// being locked and let go again and again.
const BREAK_SHARE: f32 = 1.2;

/// The widest angle off the camera's line (degrees) at which an enemy can
/// be locked onto when lock-on starts.
const CONE_DEG: f32 = 50.0;

/// How much nearness counts when lock-on picks its first enemy, beside how
/// near the middle of the screen it is (`score`). An enemy twice as far
/// away scores as an enemy this share of `CONE_DEG` further off the
/// middle.
const NEAR_WEIGHT: f32 = 0.35;

/// How long (ms) the lock holds an enemy that no line of sight reaches.
const UNSEEN_MS: f32 = 1500.0;

/// The right stick counts as flicked once it is pushed this far (0 to 1)
/// after resting under `FLICK_REST`.
const FLICK_ON: f32 = 0.7;

/// The right stick must come back under this push (0 to 1) before it can
/// flick again.
const FLICK_REST: f32 = 0.3;

/// The least time (ms) between two flicks that step.
const FLICK_COOLDOWN_MS: f32 = 200.0;

/// How far off the flick's direction (degrees, on the screen) an enemy may
/// lie and still be stepped to.
const FLICK_CONE_DEG: f32 = 45.0;

/// The give of the camera, in degrees: how far the enemy may drift across
/// the screen, and up or down it, before the camera turns to catch up. The
/// character has none across the screen: it faces the enemy squarely, for
/// its blows to land (`YAW_RATE`), and the camera turns round it by the
/// difference (`LockOn::orbit`).
const GIVE_YAW_DEG: f32 = 4.2;

/// How much of the turn from the character's back that the line over the
/// shoulder to the enemy asks of the camera it takes (`steer`): a share, so
/// the camera stays nearer behind the character's back and the enemy stands
/// a little off the middle of the screen, on the shoulder's other side. And
/// the most it ever turns from behind the back (degrees): close by, or with
/// the enemy and the character moving apart across the screen, the line
/// over the shoulder swings far round, and the camera would end up beside
/// the character.
const BEHIND_SHARE: f32 = 0.5;
const MOST_AROUND_DEG: f32 = 15.0;

/// How far toward the screen's edges (shares of the way from the middle)
/// an enemy the lock went to may stand for the camera to hold still, the
/// reticle alone moving: one in sight next to the enemy before, however
/// close by and so far apart in degrees. Nearer the edge or off the screen,
/// the camera turns onto it.
const SWAP_HOLD_ACROSS: f32 = 0.5;
const SWAP_HOLD_UP: f32 = 0.7;

/// The widest screen the hold's part of it grows with (16:9): on a wider
/// one it keeps a 16:9 screen's width in the middle.
const WIDEST_HOLD_ASPECT: f32 = 16.0 / 9.0;

/// How long (ms) the camera takes to bring an enemy the lock went to well
/// inside the screen from where it stood to the middle, slowly
/// (`held_off`).
const RECENTRE_HELD_MS: f32 = 2000.0;

/// How much longer than the view's turn onto an object stepped to
/// (`target_view::turn_ms`) the camera's turn onto another enemy takes, and
/// the least it takes (ms): a slower glide, never a flick.
const SWAP_TURN_SLOWER: f32 = 4.0;
const SWAP_TURN_LEAST_MS: f32 = 700.0;
const GIVE_PITCH_DEG: f32 = 2.0;

/// How fast the character turns across the screen onto the enemy: this
/// share of the way left each second, eased (`follow`).
const YAW_RATE: f32 = 12.0;

/// How fast the view catches up with an enemy past the give: this share of
/// what is past the give each second, eased (`follow`).
const CATCH_RATE: f32 = 7.0;

/// How fast the view drifts back onto an enemy inside the give: this share
/// of the way each second, eased.
const DRIFT_RATE: f32 = 0.6;

/// How far up the view tilts (degrees) for an enemy right in front of the
/// player; below 0, how far down. The tilt shrinks to nothing at
/// `LIFT_RANGE_M`. Down, so a close enemy, which the camera above and
/// behind the character looks down onto, stays up in the middle of the
/// screen and not near its bottom.
const LIFT_DEG: f32 = 0.0;
const LIFT_RANGE_M: f32 = 6.0;

/// The furthest down (degrees) the lock tilts the view: the camera, which
/// rises behind the character as the view tilts down, goes no higher than
/// this puts it. An enemy close by that this leaves low on the screen is
/// kept on it by the camera standing further back (`play_view`'s
/// `lock_reach`), not by looking down onto it from above.
const STEEPEST_DOWN_DEG: f32 = 10.0;

/// A creature this tall or taller (metres) has four lock points
/// (`points`).
const LARGE_M: f32 = 2.6;

/// How high up its body (a share of its height) each lock point is: the
/// torso (upper chest, centre of mass), the head of a large creature and
/// its legs.
const TORSO_SHARE: f32 = 0.6;
const HEAD_SHARE: f32 = 0.88;
const LEGS_SHARE: f32 = 0.22;

/// How far out to each side a large creature's leg points stand, as a
/// share of its reach.
const LEGS_APART: f32 = 0.45;

/// How long (ms) the camera takes to come back behind the character when
/// lock-on finds no enemy (`recentre`).
const RECENTRE_MS: f32 = 250.0;

/// A part of an enemy that the lock can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Torso,
    Head,
    LeftLeg,
    RightLeg,
}

/// A lock point: an enemy (its object number and its id) and one of its
/// parts, at `at` (the game's space, metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    pub object: u32,
    pub id: sim::SimId,
    pub part: Part,
    pub at: [f32; 3],
}

/// The enemy and the part the lock holds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Locked {
    id: sim::SimId,
    object: u32,
    part: Part,
}

/// The lock, while the player is locked on, and what it asks of the view.
#[derive(Resource, Default)]
pub struct LockOn {
    locked: Option<Locked>,
    /// Where the view should look this frame while locked on (degrees:
    /// pitch down, yaw), which `sim_host::PlayerInput::read` turns it
    /// toward (`follow`). Its yaw is the way from the character to the
    /// enemy, so the character, which faces the view's yaw, faces it.
    pub(crate) aim: Option<Vec2>,
    /// The camera's own yaw while locked on (degrees), which follows the
    /// enemy with the camera's give (`camera_follow`), apart from the
    /// character's facing.
    pub(crate) camera_yaw: Option<f32>,
    /// The camera's eased turn onto the enemy the lock went to (`swaps`), as
    /// the view's onto an object stepped to off the screen
    /// (`target_view::eased`): the yaw it started from, how long it takes
    /// (ms) and how long it has run.
    camera_turn: Option<(f32, f32, f32)>,
    /// For an enemy the lock went to well inside the screen
    /// (`Eye::well_inside`): how far off the way from the character to it
    /// the camera looked then (degrees), and how long ago (ms). The camera tracks it there and
    /// brings it to the middle slowly over `RECENTRE_HELD_MS` (`held_off`),
    /// unless it leaves that part of the screen first.
    hold_off: Option<(f32, f32)>,
    /// The camera's turn round the character this frame while locked on
    /// (degrees, as `camera_tune::Orbit::yaw`): from the character's
    /// facing to the camera's own yaw.
    pub(crate) orbit: Option<f32>,
    /// The lock point this frame (the game's space, metres), which the
    /// reticle is centred on (`target_view::project`).
    pub(crate) point: Option<[f32; 3]>,
    /// How long (ms of the game's time) no line of sight has reached the lock
    /// point. A paused game or a screen that stops it does not count, so an
    /// enemy behind a pillar as the game pauses is still held afterwards.
    unseen_ms: f32,
    /// The game's time on the last snapshot seen (sim ms), for `unseen_ms`.
    seen_ms: Option<u64>,
    /// The right stick has rested since its last flick.
    flick_armed: bool,
    /// How long (ms) until the right stick may flick again.
    flick_wait_ms: f32,
    /// How long (ms) the camera still has to come back behind the
    /// character (`recentre`).
    recentre_ms: f32,
    /// How many times the lock has gone to another enemy or another of its
    /// points (a step or a flick): the Dot style's ring pulses at each
    /// (`swap_pulse`).
    pub(crate) swaps: u32,
    /// The area the lock was taken in (`SceneSwap::generation`). A new area
    /// or a loaded save lets go: the enemy held is gone, and its id may
    /// name another creature there.
    generation: Option<u32>,
}

impl LockOn {
    /// Whether the camera is coming back behind the character after lock-on
    /// found no enemy (`recentre`). The free camera then follows the orbit
    /// the lock eases, not its own heading (`play_view`).
    pub(crate) fn recentring(&self) -> bool {
        self.recentre_ms > 0.0
    }

    /// Whether the player is locked on.
    pub fn on(&self) -> bool {
        self.locked.is_some()
    }

    /// The object number of the enemy locked onto, once this frame's checks
    /// have found it still an enemy (`LockOn::point` is set only then).
    pub(crate) fn object(&self) -> Option<u32> {
        self.point.and(self.locked).map(|locked| locked.object)
    }

    fn release(&mut self) {
        self.camera_yaw = None;
        self.camera_turn = None;
        self.hold_off = None;
        self.orbit = None;
        self.locked = None;
        self.aim = None;
        self.point = None;
        self.unseen_ms = 0.0;
    }
}

/// How long the Dot style's ring takes to swell out after the lock goes to
/// another enemy (ms).
pub(crate) const PULSE_OUT_MS: f32 = 70.0;

/// How long the whole pulse lasts, out and back to its usual size (ms).
pub(crate) const PULSE_MS: f32 = 260.0;

/// How far the Dot style's ring has swollen `ms` after a swap, from 0 (its
/// usual size) to 1: it swells out quickly, then eases back in.
pub(crate) fn swap_pulse(ms: f32) -> f32 {
    if !(0.0..PULSE_MS).contains(&ms) {
        return 0.0;
    }
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    if ms < PULSE_OUT_MS {
        smooth(ms / PULSE_OUT_MS)
    } else {
        1.0 - smooth((ms - PULSE_OUT_MS) / (PULSE_MS - PULSE_OUT_MS))
    }
}

/// Whether the player is locked on (`LockOn::on`), for systems that may
/// run without the resource.
pub(crate) fn on(lock: Option<&LockOn>) -> bool {
    lock.is_some_and(LockOn::on)
}

/// Whether lock-on is bringing the camera back behind the character
/// (`LockOn::recentring`), for systems that may run without the resource.
pub(crate) fn recentring(lock: Option<&LockOn>) -> bool {
    lock.is_some_and(LockOn::recentring)
}

/// The middle of a creature's torso (the game's space, metres): the point
/// the lock and the Dot style of the enemy reticle are centred on.
pub(crate) fn torso(candidate: &Candidate) -> [f32; 3] {
    candidate.up(TORSO_SHARE)
}

/// `candidate`'s lock points, with the creature facing `facing` degrees.
/// A creature `LARGE_M` tall or taller has its head, its torso and its two
/// legs. Any other has its torso alone.
pub(crate) fn points(candidate: &Candidate, facing: f32) -> Vec<(Part, [f32; 3])> {
    let mut points = vec![(Part::Torso, torso(candidate))];
    if candidate.height >= LARGE_M {
        let (sin, cos) = facing.to_radians().sin_cos();
        // To the creature's own right, across the floor.
        let right = [sin, -cos];
        let legs = candidate.up(LEGS_SHARE);
        let apart = candidate.radius * LEGS_APART;
        let leg = |side: f32| {
            [
                legs[0] + right[0] * apart * side,
                legs[1] + right[1] * apart * side,
                legs[2],
            ]
        };
        points.push((Part::Head, candidate.up(HEAD_SHARE)));
        points.push((Part::LeftLeg, leg(-1.0)));
        points.push((Part::RightLeg, leg(1.0)));
    }
    points
}

/// The enemies of the player whose body is `me` in `snapshot`, as targets
/// (`sim::target::candidates`). An enemy is a living creature that may be
/// targeted, is not of the party, and is hostile to the player's faction by
/// the standings as scripts left them. Doors, placeables, traps, corpses,
/// downed players and friendly or neutral characters are never enemies.
/// Each comes with its id and the way it faces (degrees). Only these can
/// be locked onto, stepped to or flicked to, and a locked enemy that
/// stops being one here lets go of the lock that frame.
fn foes(
    level: &sim::Level,
    snapshot: &sim::Snapshot,
    me: sim::SimId,
) -> Vec<(Candidate, sim::SimId, f32)> {
    let instances = sim::Instances::in_snapshot(level, snapshot);
    sim::target::candidates(level, snapshot, Some(me))
        .into_iter()
        .filter(|candidate| candidate.kind == ObjectKind::Creature)
        .filter_map(|candidate| {
            let entity = sim::target::entity(snapshot, candidate.index)?;
            if !enemy(level, snapshot, &instances, entity) {
                return None;
            }
            let facing = entity.player.as_ref().map_or(0.0, |player| player.view[1]);
            Some((candidate, entity.id, facing))
        })
        .collect()
}

/// Whether `entity` is an enemy of the player's, as lock-on and aim assist
/// both take one: a living, unhidden creature not lying ready to be revived,
/// hostile to the player by the standings as scripts left them, and never a
/// party member, whatever its faction says (a companion under a script's or
/// a power's hostile faction).
pub(crate) fn enemy(
    level: &sim::Level,
    snapshot: &sim::Snapshot,
    instances: &sim::Instances,
    entity: &sim::EntityState,
) -> bool {
    let Some(fighter) = entity.fighter.as_ref() else {
        return false;
    };
    if sim::target::revivable(entity)
        || !fighter.alive()
        || fighter.hidden
        || sim::party_member(entity)
    {
        return false;
    }
    let Some(sheet) = entity
        .sheet
        .or_else(|| instances.of_entity(entity).and_then(|facts| facts.sheet))
    else {
        return false;
    };
    level.module().is_some_and(|module| {
        snapshot.standings(module).hostile(
            fighter.faction.unwrap_or(sheet.faction),
            sim::combat::sheet::factions::PLAYER,
        )
    })
}

/// Every lock point of `foes`.
fn all_points(foes: &[(Candidate, sim::SimId, f32)]) -> Vec<Point> {
    foes.iter()
        .flat_map(|(candidate, id, facing)| {
            points(candidate, *facing)
                .into_iter()
                .map(|(part, at)| Point {
                    object: candidate.index,
                    id: *id,
                    part,
                    at,
                })
        })
        .collect()
}

/// The camera as the scene drew it last: where it stands and the way it
/// looks (the game's space, metres), its place in Bevy's space, and the
/// camera itself, for points on the screen.
struct Eye<'a> {
    from: Vec3,
    forward: Vec3,
    place: &'a GlobalTransform,
    camera: &'a Camera,
}

impl Eye<'_> {
    /// Where `at` (the game's space, metres) is on the screen: x to the
    /// right and y up, from -1 to 1 across the window's height (the width
    /// scaled to match, so that directions on the screen keep their
    /// angles). None behind the camera.
    fn on_screen(&self, at: [f32; 3]) -> Option<Vec2> {
        let bevy = game_to_bevy() * Vec3::from_array(at);
        if self.place.affine().inverse().transform_point3(bevy).z > 0.0 {
            return None;
        }
        let ndc = self.camera.world_to_ndc(self.place, bevy)?;
        let aspect = self
            .camera
            .logical_viewport_size()
            .map_or(1.0, |size| size.x / size.y.max(1.0));
        Some(Vec2::new(ndc.x * aspect, ndc.y))
    }

    /// Whether `at` (the game's space, metres) stands well inside the
    /// screen: within `SWAP_HOLD_ACROSS` of the way from the middle to the
    /// left or right edge (of a 16:9 screen at most, `WIDEST_HOLD_ASPECT`),
    /// and `SWAP_HOLD_UP` of the way to the top or bottom.
    fn well_inside(&self, at: [f32; 3]) -> bool {
        let bevy = game_to_bevy() * Vec3::from_array(at);
        if self.place.affine().inverse().transform_point3(bevy).z > 0.0 {
            return false;
        }
        // Across, measured in heights (the view's angles), and never wider
        // than on a 16:9 screen: an ultrawide one holds for the same part
        // of the view, not more of it.
        let aspect = self
            .camera
            .logical_viewport_size()
            .map_or(WIDEST_HOLD_ASPECT, |size| size.x / size.y.max(1.0));
        let across = SWAP_HOLD_ACROSS * aspect.min(WIDEST_HOLD_ASPECT);
        self.camera
            .world_to_ndc(self.place, bevy)
            .is_some_and(|ndc| (ndc.x * aspect).abs() <= across && ndc.y.abs() <= SWAP_HOLD_UP)
    }

    /// How much further down (degrees) the camera would have to look for its
    /// line to meet `at` (the game's space, metres): the pitch from the camera
    /// to it, less the pitch the camera looks at. `None` with no line.
    fn pitch_off(&self, at: [f32; 3]) -> Option<f32> {
        let to = Vec3::from_array(at) - self.from;
        let flat = |v: Vec3| Vec2::new(v.x, v.y).length();
        if flat(to) <= 0.0 || flat(self.forward) <= 0.0 {
            return None;
        }
        let down = |v: Vec3| (-v.z).atan2(flat(v)).to_degrees();
        Some(down(to) - down(self.forward))
    }

    /// The angle (degrees) between the camera's line and the way to `at`.
    fn off_line(&self, at: [f32; 3]) -> f32 {
        let to = Vec3::from_array(at) - self.from;
        to.normalize_or_zero()
            .dot(self.forward)
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    }
}

/// How well `point` suits as the first enemy locked onto: lower is better.
/// It is mostly how far off the middle of the screen the point lies, and
/// partly how far away it stands (`NEAR_WEIGHT`).
fn score(off_line_deg: f32, distance_m: f32) -> f32 {
    off_line_deg / CONE_DEG + NEAR_WEIGHT * distance_m / MAX_LOCK_M
}

/// The lock point nearest the middle of the screen, from `seen` (the points
/// in range and in sight), each with how far off the camera's line it lies
/// (degrees) and how far it stands from the player (metres). Points wider
/// than `CONE_DEG` off the line are left out.
fn acquire(seen: &[(Point, f32, f32)]) -> Option<Point> {
    seen.iter()
        .filter(|(_, off, _)| *off <= CONE_DEG)
        .min_by(|a, b| score(a.1, a.2).total_cmp(&score(b.1, b.2)))
        .map(|(point, ..)| *point)
}

/// The lock point that a step from `current` goes to: `step` places on (to
/// the right) or back (to the left) in `order`, round again past either
/// end. `order` holds the points left to right as the camera sees them.
fn stepped(order: &[Point], current: Locked, step: i32) -> Option<Point> {
    let at = order
        .iter()
        .position(|point| point.id == current.id && point.part == current.part)?;
    let count = order.len() as i32;
    let next = (at as i32 + step).rem_euclid(count) as usize;
    (next != at).then(|| order[next])
}

/// The lock point that a flick of the right stick the way `toward` (x to
/// the right, y up) goes to from the one at `from` on the screen: of
/// `others` (each with its place on the screen), the one whose way from
/// `from` lies nearest the flick's, within `FLICK_CONE_DEG` of it. Of
/// points about as well aligned, the nearer wins.
fn flicked(from: Vec2, toward: Vec2, others: &[(Point, Vec2)]) -> Option<Point> {
    let toward = toward.normalize_or_zero();
    others
        .iter()
        .filter_map(|(point, at)| {
            let way = *at - from;
            let length = way.length();
            if length <= f32::EPSILON {
                return None;
            }
            let off = (way / length)
                .dot(toward)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            (off <= FLICK_CONE_DEG).then_some((*point, off / FLICK_CONE_DEG + length))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(point, _)| point)
}

/// The lock point the lock goes to when the enemy `gone` is no longer a foe
/// (killed, or no longer an enemy): of the other enemies' points in range
/// (`MAX_LOCK_M`) and in sight, the torso nearest to the player, or, with no
/// torso there, the nearest point. `None` with no other enemy there.
fn next_enemy(
    points: &[Point],
    gone: sim::SimId,
    away: &impl Fn([f32; 3]) -> f32,
    sight: &impl Fn(&Point) -> bool,
) -> Option<Point> {
    let open = |point: &&Point| point.id != gone && away(point.at) <= MAX_LOCK_M && sight(point);
    let nearest = |torso: bool| {
        points
            .iter()
            .filter(open)
            .filter(|point| !torso || point.part == Part::Torso)
            .min_by(|a, b| away(a.at).total_cmp(&away(b.at)))
            .copied()
    };
    nearest(true).or_else(|| nearest(false))
}

/// How far off the way from the character to an enemy switched to the
/// camera aims (degrees), `ms` after the switch: from `start` (where it
/// stood) to `centred` (the line over the shoulder, which puts the enemy in
/// the middle of the screen) over `RECENTRE_HELD_MS`: it starts at once and
/// slows to a stop (`glide`).
fn held_off(start: f32, centred: f32, ms: f32) -> f32 {
    start + (centred - start) * glide(ms / RECENTRE_HELD_MS)
}

/// How far the camera's turn onto another enemy has come at `share` of its
/// time (0 to 1): it turns at once, fastest at the start, and slows all the
/// way to a stop on the enemy (an ease out). It never waits before turning.
fn glide(share: f32) -> f32 {
    let left = 1.0 - share.clamp(0.0, 1.0);
    1.0 - left * left * left
}

/// The camera's own yaw while locked on, from `yaw` toward `aim` (degrees)
/// in `seconds`, with the camera's give: the enemy may drift
/// `GIVE_YAW_DEG` across the screen before the camera catches up quickly
/// (`CATCH_RATE`); inside it, the camera drifts back onto the enemy slowly
/// (`DRIFT_RATE`). Both ease out as they near.
fn camera_follow(yaw: f32, aim: f32, seconds: f32) -> f32 {
    let eased = |rate: f32| 1.0 - (-rate * seconds).exp();
    let off = sim::combat::mind::turn(aim, yaw);
    let past = off.signum() * (off.abs() - GIVE_YAW_DEG).max(0.0);
    yaw + past * eased(CATCH_RATE) + (off - past) * eased(DRIFT_RATE)
}

/// The turn (degrees: x to the right, y down, as `sim_host::Look::turn`
/// takes them) that brings a view at `view` (pitch down, yaw) toward `aim`
/// in `seconds`. Across the screen it turns straight onto the enemy
/// (`YAW_RATE`), so the character faces it. Up and down it has the
/// camera's give: past the give (`GIVE_PITCH_DEG`) the view catches up
/// quickly (`CATCH_RATE`), and inside it, it drifts back slowly
/// (`DRIFT_RATE`). All ease out as they near.
pub(crate) fn follow(view: Vec2, aim: Vec2, seconds: f32) -> Vec2 {
    let eased = |rate: f32| 1.0 - (-rate * seconds).exp();
    let along = |off: f32, give: f32| {
        let past = off.signum() * (off.abs() - give).max(0.0);
        past * eased(CATCH_RATE) + (off - past) * eased(DRIFT_RATE)
    };
    let yaw = sim::combat::mind::turn(aim.y, view.y);
    let pitch = aim.x - view.x;
    Vec2::new(-yaw * eased(YAW_RATE), along(pitch, GIVE_PITCH_DEG))
}

/// How far up (degrees) the view tilts for an enemy `distance_m` away
/// (`LIFT_DEG`).
fn lift(distance_m: f32) -> f32 {
    LIFT_DEG * (1.0 - distance_m / LIFT_RANGE_M).clamp(0.0, 1.0)
}

/// Whether a line of sight reaches `at` (the game's space, metres) from
/// the camera or from the player's eyes, past nothing solid but object
/// `object` itself (`sim::target::in_sight_near`). Both are tried, so the
/// camera pushed against a wall does not lose an enemy the player sees.
fn in_sight(
    level: &sim::Level,
    states: Option<&[u8]>,
    (camera, eyes): ([f32; 3], [f32; 3]),
    at: [f32; 3],
    object: u32,
) -> bool {
    [camera, eyes]
        .into_iter()
        .any(|from| sim::target::in_sight_near(level, states, from, at, object))
}

/// The input lock-on reads.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct LockInput<'w, 's> {
    actions: Option<Res<'w, Actions>>,
    wheel: MessageReader<'w, 's, MouseWheel>,
    ui: Option<Res<'w, Ui>>,
    replies: Option<Res<'w, ReplyInput>>,
    showing: Option<Res<'w, Showing>>,
    picking: Option<Res<'w, ActionPickState>>,
    power_wheel: Option<Res<'w, ActionWheelState>>,
    aim: Option<Res<'w, Aim>>,
    /// Photo mode zooms with the wheel, so the wheel steps no lock then.
    photo: Option<Res<'w, PhotoMode>>,
    time: Res<'w, Time<Real>>,
}

/// The world lock-on reads.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct LockWorld<'w, 's> {
    presented: Option<Res<'w, PresentedSnapshot>>,
    own: Option<Res<'w, OwnSeat>>,
    swap: Option<Res<'w, SceneSwap>>,
    doors: Option<Res<'w, PresentedDoors>>,
    cameras: Query<'w, 's, (&'static GlobalTransform, &'static Camera), SceneCamera>,
}

/// Each frame, before the camera and the player's command: the Lock-On key
/// locks on or lets go; the lock is kept or let go (see the module's
/// documentation); the step keys, the mouse wheel and the right stick's
/// flicks step; and the view's aim at the lock point is worked out
/// (`LockOn::aim`).
#[allow(clippy::too_many_arguments)]
fn steer(
    input: LockInput,
    world: LockWorld,
    mut lock: ResMut<LockOn>,
    mut lock_state: ResMut<ActionLockState>,
    orbit: Option<ResMut<Orbit>>,
    look_turn: Option<ResMut<LookTurn>>,
    dump: (ResMut<DumpFacts>, Res<DumpDue>),
) {
    steer_inner(input, world, &mut lock, orbit, look_turn, dump);
    *lock_state = ActionLockState {
        on: lock.on(),
        recentring: lock.recentring(),
        orbit: lock.orbit,
        camera_yaw: lock.camera_yaw,
        point: lock.point,
        object: lock.object(),
        aim: lock.aim,
        swaps: lock.swaps,
    };
}

#[allow(clippy::too_many_arguments)]
fn steer_inner(
    mut input: LockInput,
    world: LockWorld,
    lock: &mut LockOn,
    mut orbit: Option<ResMut<Orbit>>,
    mut look_turn: Option<ResMut<LookTurn>>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    let dt_ms = input.time.delta_secs() * 1000.0;
    let wheel = wheel_turned(&mut input.wheel);
    lock.aim = None;
    lock.point = None;
    lock.orbit = None;
    // The swaps before this frame's steps, to tell one made now.
    let swaps_before = lock.swaps;
    lock.flick_wait_ms = (lock.flick_wait_ms - dt_ms).max(0.0);
    recentre(lock, orbit.as_deref_mut(), dt_ms);
    // A conversation or a movie lets go. A screen keeps the lock, but
    // nothing is pressed meanwhile.
    let talking = input
        .replies
        .as_deref()
        .is_some_and(|replies| replies.active)
        || input.showing.as_deref().is_some_and(|showing| showing.0);
    let busy = input_busy(
        input.ui.as_deref(),
        input.replies.as_deref(),
        input.showing.as_deref(),
    );
    let actions = input.actions.as_deref().filter(|_| !busy);
    let pressed = |action| actions.is_some_and(|actions| actions.pressed(action));
    // A blaster in hand cannot lock on.
    let gun = input
        .aim
        .as_deref()
        .is_some_and(|aim| matches!(aim.1, Hands::Blaster | Hands::BlasterAds));
    let toggled = pressed(Action::LockOn);
    if talking || gun || (toggled && lock.on()) {
        lock.release();
        if toggled || talking {
            note(&mut facts, &dump_due, lock);
            return;
        }
    }
    let (Some(presented), Some(own), Some(swap)) = (
        world.presented.as_deref(),
        world.own.as_deref(),
        world.swap.as_deref(),
    ) else {
        lock.release();
        return;
    };
    if lock.generation != Some(swap.generation) {
        lock.generation = Some(swap.generation);
        lock.release();
        lock.recentre_ms = 0.0;
    }
    let snapshot = presented.0.current();
    let sim_dt_ms = lock
        .seen_ms
        .replace(snapshot.time_ms)
        .map_or(0, |was| snapshot.time_ms.saturating_sub(was)) as f32;
    let level = &swap.level;
    let Some((me, ps)) = snapshot
        .standing(own.0)
        .and_then(|entity| Some((entity, entity.player?)))
    else {
        lock.release();
        note(&mut facts, &dump_due, lock);
        return;
    };
    let Ok((place, camera)) = world.cameras.single() else {
        return;
    };
    let to_game = game_to_bevy().inverse();
    let eye = Eye {
        from: to_game * place.translation(),
        forward: (to_game * *place.forward()).normalize_or_zero(),
        place,
        camera,
    };
    let feet = sim::math::scale(
        [
            ps.origin[0],
            ps.origin[1],
            ps.origin[2] + sim::motion::SOLE_Z,
        ],
        collision::UNIT,
    );
    let eyes = [feet[0], feet[1], feet[2] + sim::target::EYES];
    let states = world
        .doors
        .as_deref()
        .zip(world.swap.as_ref())
        .and_then(|(doors, swap)| doors.of(&presented.0, swap));
    let foes = foes(level, snapshot, me.id);
    let points = all_points(&foes);
    let away = |at: [f32; 3]| sim::math::length(sim::math::sub(at, feet));
    let sight = |point: &Point| {
        in_sight(
            level,
            states.as_deref(),
            (eye.from.to_array(), eyes),
            point.at,
            point.object,
        )
    };
    if toggled && !gun && !lock.on() {
        let seen: Vec<(Point, f32, f32)> = points
            .iter()
            .filter(|point| away(point.at) <= MAX_LOCK_M)
            .filter(|point| sight(point))
            .map(|point| (*point, eye.off_line(point.at), away(point.at)))
            .collect();
        match acquire(&seen) {
            Some(point) => {
                lock.locked = Some(Locked {
                    id: point.id,
                    object: point.object,
                    part: point.part,
                });
                lock.unseen_ms = 0.0;
                lock.flick_armed = false;
                lock.recentre_ms = 0.0;
            }
            None => {
                // Nothing to lock onto: the camera comes back behind the
                // character, level.
                lock.recentre_ms = RECENTRE_MS;
                if let Some(look_turn) = look_turn.as_deref_mut() {
                    look_turn.0 = Some(Turning {
                        total: Vec2::new(0.0, -ps.view[0]),
                        span_ms: RECENTRE_MS,
                        done_ms: 0.0,
                        kept_moving: true,
                    });
                }
            }
        }
    }
    let Some(locked) = lock.locked else {
        note(&mut facts, &dump_due, lock);
        return;
    };
    // The enemy as the lock holds it now: still a foe, still in range.
    let held = points
        .iter()
        .find(|point| point.id == locked.id && point.part == locked.part)
        .or_else(|| points.iter().find(|point| point.id == locked.id))
        .copied();
    // An enemy gone from the foes (killed, or no longer an enemy) hands the
    // lock to the nearest other enemy in range and in sight, its torso
    // before its other points (`next_enemy`). With none, the lock lets go.
    let held = held.or_else(|| {
        let next = next_enemy(&points, locked.id, &away, &sight)?;
        lock.locked = Some(Locked {
            id: next.id,
            object: next.object,
            part: next.part,
        });
        lock.unseen_ms = 0.0;
        lock.swaps = lock.swaps.wrapping_add(1);
        Some(next)
    });
    let Some(point) = held.filter(|point| away(point.at) <= MAX_LOCK_M * BREAK_SHARE) else {
        lock.release();
        note(&mut facts, &dump_due, lock);
        return;
    };
    lock.unseen_ms = if sight(&point) {
        0.0
    } else {
        lock.unseen_ms + sim_dt_ms
    };
    if lock.unseen_ms > UNSEEN_MS {
        lock.release();
        note(&mut facts, &dump_due, lock);
        return;
    }
    let mut point = point;
    // Steps and flicks, to the other lock points in range and in sight.
    let others: Vec<Point> = points
        .iter()
        .filter(|other| away(other.at) <= MAX_LOCK_M)
        .filter(|other| (other.id, other.part) == (point.id, point.part) || sight(other))
        .copied()
        .collect();
    let cycled = i32::from(pressed(Action::NextInteraction))
        - i32::from(pressed(Action::PreviousInteraction));
    // The wheel up goes back, as on the target's actions (`target_view`),
    // unless an item key or the power wheel has it, or the camera's orbit
    // key or photo mode zooms with it.
    let wheel_free = !input
        .picking
        .as_deref()
        .is_some_and(|picking| picking.holding)
        && !input.power_wheel.as_deref().is_some_and(|wheel| wheel.open)
        && !actions
            .is_some_and(|actions| actions.held(Action::Orbit) || actions.held(Action::FreeLook))
        && !input.photo.as_deref().is_some_and(PhotoMode::is_on);
    // No turn of the wheel is no step: 0.0's `signum` is 1.
    let wheeled = if wheel_free && actions.is_some() && wheel != 0.0 {
        -(wheel.signum() as i32)
    } else {
        0
    };
    let step = (cycled + wheeled).signum();
    let current = Locked {
        id: point.id,
        object: point.object,
        part: point.part,
    };
    let mut moved = None;
    if step != 0 {
        // Left to right as the camera sees them, by their bearing from its
        // line across the floor; the higher first where two share one.
        let mut order: Vec<(f32, Point)> = others
            .iter()
            .map(|other| {
                let to = Vec3::from_array(other.at) - eye.from;
                let ahead = Vec2::new(eye.forward.x, eye.forward.y).normalize_or_zero();
                let right = Vec2::new(ahead.y, -ahead.x);
                let flat = Vec2::new(to.x, to.y);
                (flat.dot(right).atan2(flat.dot(ahead)), *other)
            })
            .collect();
        order.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(b.1.at[2].total_cmp(&a.1.at[2]))
                .then(a.1.object.cmp(&b.1.object))
        });
        let order: Vec<Point> = order.into_iter().map(|(_, point)| point).collect();
        moved = stepped(&order, current, step);
    }
    // A flick of the right stick (a pad's alone): the stick pushed far
    // after resting, once each `FLICK_COOLDOWN_MS` at most.
    let stick = actions.map_or(Vec2::ZERO, |actions| actions.aim);
    if stick.length() < FLICK_REST {
        lock.flick_armed = true;
    }
    if moved.is_none()
        && lock.flick_armed
        && lock.flick_wait_ms <= 0.0
        && stick.length() >= FLICK_ON
    {
        lock.flick_armed = false;
        lock.flick_wait_ms = FLICK_COOLDOWN_MS;
        if let Some(from) = eye.on_screen(point.at) {
            let placed: Vec<(Point, Vec2)> = others
                .iter()
                .filter(|other| (other.id, other.part) != (point.id, point.part))
                .filter_map(|other| Some((*other, eye.on_screen(other.at)?)))
                .collect();
            moved = flicked(from, stick, &placed);
        }
    }
    if let Some(next) = moved {
        point = next;
        lock.swaps = lock.swaps.wrapping_add(1);
        lock.locked = Some(Locked {
            id: next.id,
            object: next.object,
            part: next.part,
        });
        lock.unseen_ms = 0.0;
    }
    // The view's aim. Its yaw is the way from the character to the lock
    // point, so the character, which faces the view's yaw while locked on,
    // faces the enemy and its blows land. Its pitch is from the crosshair
    // (the line the camera looks along, `sim::combat::mind::crosshair`),
    // tilted up for an enemy close by (`lift`).
    let target = sim::math::scale(point.at, 1.0 / collision::UNIT);
    let (pitch, sight_yaw) = sim::combat::mind::aim(sim::combat::mind::crosshair(&ps), target);
    let (_, yaw) = sim::combat::mind::aim(ps.origin, target);
    // The line over the shoulder, turned back toward the character's back
    // (`BEHIND_SHARE`) and never further round than `MOST_AROUND_DEG`.
    // Only where the camera aims is held so; the camera itself eases there
    // (`camera_follow`), so it never takes up the line's small jumps (the
    // ticks the character moves in, the lock point swaying with the enemy).
    let sight_yaw = yaw
        + (sim::combat::mind::turn(sight_yaw, yaw) * BEHIND_SHARE)
            .clamp(-MOST_AROUND_DEG, MOST_AROUND_DEG);
    // The camera keeps its own yaw, following the line from the crosshair
    // (the camera's own line, over the shoulder) to the enemy with its give
    // (`camera_follow`), so the enemy stands in the middle of the screen
    // whichever shoulder the camera is over. It turns round the character
    // by the difference from the character's facing, which is the way from
    // the character to the enemy (`camera_tune::steer`).
    // On the first locked frame the camera starts from where it truly
    // points (the camera's own line), not from the character's facing: a
    // camera turned round the character does not jump behind it first.
    let camera_yaw = lock.camera_yaw.unwrap_or_else(|| {
        if eye.forward == Vec3::ZERO {
            ps.view[1]
        } else {
            sim::combat::mind::aim(eye.from.to_array(), (eye.from + eye.forward).to_array()).1
        }
    });
    let off = sim::combat::mind::turn(sight_yaw, camera_yaw);
    // The lock gone to another enemy: one well inside the screen
    // (`Eye::well_inside`) takes the reticle alone. The camera does not turn
    // onto it, but tracks it where it stands on the screen (`LockOn::hold_off`).
    // One further out, or one tracked so that leaves that part of the
    // screen, is turned onto at once, slowing all the way onto it (`glide`),
    // at a quarter the speed of the view's turn onto an object stepped to
    // (`SWAP_TURN_SLOWER`, at least `SWAP_TURN_LEAST_MS`).
    let swapped = lock.swaps != swaps_before;
    let inside = eye.well_inside(point.at);
    if swapped {
        // A step during a turn starts a new turn from where the camera is now,
        // not the old turn's start: the camera never jumps on to the new
        // enemy at the old turn's progress.
        lock.camera_turn = None;
        // Measured from the way from the character to the enemy, which its
        // turning on the spot leaves be, not from the line over the
        // shoulder, which swings with it.
        lock.hold_off = inside.then_some((sim::combat::mind::turn(camera_yaw, yaw), 0.0));
    }
    let turn_now = lock.camera_turn.is_none()
        && ((swapped && lock.hold_off.is_none()) || (lock.hold_off.is_some() && !inside));
    if turn_now {
        lock.hold_off = None;
        let span = (turn_ms(Vec2::new(off, 0.0)) * SWAP_TURN_SLOWER).max(SWAP_TURN_LEAST_MS);
        lock.camera_turn = Some((camera_yaw, span, 0.0));
    }
    // Where the camera aims to look: along the line over the shoulder to
    // the enemy, or, for an enemy switched to well inside the screen, from
    // where the camera stood then (off the way from the character to the
    // enemy) to that line over `RECENTRE_HELD_MS` (`held_off`).
    let aimed = match lock.hold_off {
        Some((start, ms)) => {
            let ms = ms + dt_ms;
            lock.hold_off = (ms < RECENTRE_HELD_MS).then_some((start, ms));
            let centred = sim::combat::mind::turn(sight_yaw, yaw);
            yaw + held_off(start, centred, ms)
        }
        None => sight_yaw,
    };
    let camera_yaw = match lock.camera_turn {
        Some((from, span, done)) => {
            let done = (done + dt_ms).min(span);
            let share = if span > 0.0 { done / span } else { 1.0 };
            lock.camera_turn = (done < span).then_some((from, span, done));
            // Toward where the enemy stands now, so a moving one is met.
            from + sim::combat::mind::turn(sight_yaw, from) * glide(share)
        }
        // For an enemy the lock went to well inside the screen, the camera
        // does not turn onto it: it tracks it where it stood on the screen,
        // following its moves with the give as it follows any enemy, and
        // brings it to the middle over `RECENTRE_HELD_MS`.
        None => camera_follow(camera_yaw, aimed, dt_ms / 1000.0),
    };
    lock.camera_yaw = Some(camera_yaw);
    lock.orbit = Some(sim::combat::mind::turn(camera_yaw, yaw));
    // The view's pitch: what puts the enemy in the middle of the screen as
    // the camera truly looks. The camera stands behind and above the
    // character, and a ceiling may hold it lower, so its line is not the
    // view's; the view tilts by how far the camera's line is off the way
    // from the camera to the enemy (`Eye::pitch_off`). Without a camera, the
    // line from the crosshair.
    let pitch = eye
        .pitch_off(point.at)
        .map_or(pitch, |off| ps.view[0] + off);
    let pitch = (pitch - lift(away(point.at))).min(STEEPEST_DOWN_DEG);
    lock.aim = Some(Vec2::new(pitch, yaw));
    lock.point = Some(point.at);
    note(&mut facts, &dump_due, lock);
}

/// The camera coming back behind the character after lock-on found no
/// enemy: the orbit's turn round the character eases out over
/// `RECENTRE_MS`, and so does its pitch. The view's pitch levels through
/// `LookTurn`.
fn recentre(lock: &mut LockOn, orbit: Option<&mut Orbit>, dt_ms: f32) {
    if lock.recentre_ms <= 0.0 {
        return;
    }
    let share = (dt_ms / lock.recentre_ms).min(1.0);
    lock.recentre_ms = (lock.recentre_ms - dt_ms).max(0.0);
    // While the character stands, the mouse turned the orbit, not the
    // view: its pitch levels too, or the camera stays tilted.
    if let Some(orbit) = orbit {
        orbit.yaw -= orbit.yaw * share;
        orbit.pitch -= orbit.pitch * share;
    }
}

/// The dumps' `lock_on`: the enemy and part locked onto, and where.
fn note(facts: &mut DumpFacts, dump_due: &DumpDue, lock: &LockOn) {
    if !dump_due.0 {
        return;
    }
    facts.0.insert(
        "lock_on".into(),
        serde_json::json!({
            "on": lock.on(),
            "object": lock.object(),
            "part": lock.locked.map(|locked| format!("{:?}", locked.part)),
            "point": lock.point,
            "aim": lock.aim.map(|aim| [aim.x, aim.y]),
            "camera_yaw": lock.camera_yaw,
            "orbit": lock.orbit,
        }),
    );
}

pub struct LockOnPlugin;

impl Plugin for LockOnPlugin {
    fn build(&self, app: &mut App) {
        // After the actions are read and the run's commands are in them, and
        // before the camera reads the orbit key (`camera_tune::steer`) and
        // the player's command is made (`sim_host`).
        app.init_resource::<LockOn>()
            .init_resource::<ActionLockState>()
            .add_systems(
                PreUpdate,
                steer.after(PadSampled).after(Picked).before(CameraSteered),
            );
    }
}

/// Lock-on's rules, no window (`kjk sim probes`, group "lock-on").
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    probes::all()
}

#[cfg(feature = "probes")]
mod probes {
    use super::*;
    use sim::probe::{Checks, check};

    /// The Dot style's pulse after a swap: at rest at once, full after
    /// `PULSE_OUT_MS`, easing back to rest by `PULSE_MS`, and at rest after.
    fn swap_pulse_shape() -> Result<String, String> {
        let at = [0.0, 35.0, PULSE_OUT_MS, 165.0, PULSE_MS, 400.0].map(swap_pulse);
        let falls = (0..20)
            .map(|step| swap_pulse(PULSE_OUT_MS + step as f32 * (PULSE_MS - PULSE_OUT_MS) / 20.0))
            .collect::<Vec<_>>()
            .windows(2)
            .all(|pair| pair[1] <= pair[0]);
        check(
            at[0] == 0.0
                && at[1] > 0.0
                && (at[2] - 1.0).abs() < 1e-6
                && at[3] > 0.0
                && at[3] < 1.0
                && at[4] == 0.0
                && at[5] == 0.0
                && falls,
            format!("{at:?}, falling {falls}"),
        )
    }

    pub(super) fn all() -> Checks {
        vec![
            ("lock_on_follow_give", follow_give()),
            ("lock_on_acquire_middle", acquire_middle()),
            ("lock_on_swap_pulse", swap_pulse_shape()),
            ("lock_on_next_enemy", next_enemy_nearest()),
            ("lock_on_camera_give", camera_give()),
            ("lock_on_step_wraps", step_wraps()),
            ("lock_on_flick_direction", flick_direction()),
            ("lock_on_large_points", large_points()),
            (
                "lock_on_companions_never_enemies",
                companions_never_enemies(),
            ),
        ]
    }

    /// Lock-on's and aim assist's enemy (`enemy`) on the proving ground,
    /// its player's faction at war with the first hostile one: a creature
    /// of the hostile faction is an enemy. The same creature led by the
    /// player's seat, a companion a script has turned hostile, is not, and
    /// neither is a creature of the player's faction.
    fn companions_never_enemies() -> Result<String, String> {
        use sim::combat::sheet::{Sheet, factions};
        use sim::module::{ObjectData, Placement, Repute};
        let ground = sim::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let placed = [
            ("probe_foe", factions::HOSTILE_1, 3.0),
            ("probe_friend", factions::PLAYER, -3.0),
        ];
        for (tag, faction, x) in placed {
            let at = sim::determinism::ground_point(x, 0.0, 0.0);
            let mut object = ObjectData::unknown(tag, at, 0.0);
            object.tag = tag.into();
            object.sheet = Some(Sheet {
                faction,
                ..Sheet::dev_soldier()
            });
            data.placements.push(Placement::Own(object));
        }
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), ground.with_module(data))
            .map_err(|error| error.to_string())?;
        let snapshot = world.snapshot();
        let level = world.level().clone();
        let instances = sim::Instances::in_snapshot(&level, &snapshot);
        let tagged = |tag: &str| {
            snapshot
                .entities
                .iter()
                .find(|entity| instances.of_entity(entity).is_some_and(|f| f.tag == tag))
                .copied()
                .ok_or(format!("no {tag}"))
        };
        let foe = tagged("probe_foe")?;
        let friend = tagged("probe_friend")?;
        let mut turned = foe;
        if let Some(fighter) = turned.fighter.as_mut() {
            fighter.mind.leader = Some(sim::Seat(0));
        }
        let is = |entity: &sim::EntityState| enemy(&level, &snapshot, &instances, entity);
        let found = [is(&foe), is(&turned), is(&friend)];
        check(
            found == [true, false, false],
            format!("the foe, the companion turned hostile, the friend: {found:?}"),
        )
    }

    /// The camera keeps its give across the screen though the character
    /// faces the enemy squarely: an enemy inside the give is drifted onto
    /// slowly, one past it caught up with quickly, the right way round.
    fn camera_give() -> Result<String, String> {
        let second = 1.0 / 60.0;
        let inside = camera_follow(0.0, GIVE_YAW_DEG * 0.5, second);
        let past = camera_follow(0.0, GIVE_YAW_DEG * 4.0, second);
        let left = camera_follow(0.0, -GIVE_YAW_DEG * 4.0, second);
        check(
            inside > 0.0 && past > inside * 10.0 && (left + past).abs() < 1e-4,
            format!("inside {inside}, past {past}, left {left}"),
        )
    }

    /// The enemy locked onto gone, the lock goes to the nearest other enemy
    /// in range and in sight, by its torso though a leg is nearer; with none,
    /// to none.
    fn next_enemy_nearest() -> Result<String, String> {
        let at = |object: u32, part: Part, x: f32| Point {
            at: [x, 0.0, 0.0],
            ..point(object, part)
        };
        let points = [
            at(1, Part::Torso, 1.0),
            at(2, Part::Torso, 9.0),
            at(2, Part::LeftLeg, 8.0),
            at(3, Part::Torso, 5.0),
            at(4, Part::Torso, 3.0),
            at(5, Part::Torso, MAX_LOCK_M + 1.0),
        ];
        let away = |at: [f32; 3]| at[0];
        // Enemy 4 stands behind a wall.
        let sight = |point: &Point| point.object != 4;
        let next = next_enemy(&points, sim::SimId(1), &away, &sight);
        let alone = next_enemy(&points[..1], sim::SimId(1), &away, &sight);
        check(
            next.map(|point| (point.object, point.part)) == Some((3, Part::Torso))
                && alone.is_none(),
            format!("next {next:?}, alone {alone:?}"),
        )
    }

    fn point(object: u32, part: Part) -> Point {
        Point {
            object,
            id: sim::SimId(object),
            part,
            at: [0.0; 3],
        }
    }

    /// Across the screen the view turns straight onto the enemy, the right
    /// way round (an aim to the left, a higher yaw, turns the view left: x
    /// below 0); up and down, inside the give it drifts slowly and past it
    /// it catches up quickly.
    fn follow_give() -> Result<String, String> {
        let second = 1.0 / 60.0;
        // Across the screen there is no give: a small and a large yaw are
        // closed at the same share. Up and down there is: a pitch inside the
        // give drifts back far more slowly than one past it.
        let small = follow(Vec2::ZERO, Vec2::new(0.0, 2.0), second);
        let large = follow(Vec2::ZERO, Vec2::new(0.0, 20.0), second);
        let inside = follow(Vec2::ZERO, Vec2::new(GIVE_PITCH_DEG * 0.5, 0.0), second);
        let down = follow(Vec2::ZERO, Vec2::new(GIVE_PITCH_DEG * 4.0, 0.0), second);
        let share = |turn: Vec2, yaw: f32| -turn.x / yaw;
        check(
            small.x < 0.0
                && (share(small, 2.0) - share(large, 20.0)).abs() < 1e-5
                && share(small, 2.0) > 0.15
                && down.y > inside.y * 10.0
                && down.x == 0.0,
            format!("small {small:?}, large {large:?}, inside {inside:?}, down {down:?}"),
        )
    }

    /// The first enemy locked onto is the one nearest the middle of the
    /// screen; nearness breaks a near tie; one outside the cone is never
    /// picked.
    fn acquire_middle() -> Result<String, String> {
        let middle = acquire(&[
            (point(1, Part::Torso), 20.0, 5.0),
            (point(2, Part::Torso), 3.0, 20.0),
        ]);
        let near = acquire(&[
            (point(1, Part::Torso), 5.0, 20.0),
            (point(2, Part::Torso), 6.0, 3.0),
        ]);
        let wide = acquire(&[(point(1, Part::Torso), CONE_DEG + 1.0, 2.0)]);
        check(
            middle.map(|p| p.object) == Some(2)
                && near.map(|p| p.object) == Some(2)
                && wide.is_none(),
            format!("middle {middle:?}, near {near:?}, wide {wide:?}"),
        )
    }

    /// A step on from the last point goes round to the first, a step back
    /// from the first to the last, and a lone point stays.
    fn step_wraps() -> Result<String, String> {
        let order = [
            point(1, Part::Torso),
            point(2, Part::Torso),
            point(3, Part::Torso),
        ];
        let at = |object| Locked {
            id: sim::SimId(object),
            object,
            part: Part::Torso,
        };
        let on = stepped(&order, at(3), 1).map(|p| p.object);
        let back = stepped(&order, at(1), -1).map(|p| p.object);
        let alone = stepped(&order[..1], at(1), 1);
        check(
            on == Some(1) && back == Some(3) && alone.is_none(),
            format!("on {on:?}, back {back:?}, alone {alone:?}"),
        )
    }

    /// A flick right picks the point to the right, not the one above or to
    /// the left; a flick up picks the one above.
    fn flick_direction() -> Result<String, String> {
        let placed = [
            (point(1, Part::Torso), Vec2::new(0.5, 0.05)),
            (point(2, Part::Head), Vec2::new(0.0, 0.6)),
            (point(3, Part::Torso), Vec2::new(-0.4, 0.0)),
        ];
        let right = flicked(Vec2::ZERO, Vec2::new(1.0, 0.0), &placed).map(|p| p.object);
        let up = flicked(Vec2::ZERO, Vec2::new(0.1, 1.0), &placed).map(|p| p.object);
        let down = flicked(Vec2::ZERO, Vec2::new(0.0, -1.0), &placed);
        check(
            right == Some(1) && up == Some(2) && down.is_none(),
            format!("right {right:?}, up {up:?}, down {down:?}"),
        )
    }

    /// A creature `LARGE_M` tall has four lock points, its legs either
    /// side of it; a person has its torso alone.
    fn large_points() -> Result<String, String> {
        let body = |height: f32| Candidate {
            index: 1,
            kind: ObjectKind::Creature,
            feet: [0.0; 3],
            radius: 1.0,
            height,
            ahead: false,
            points: [None; 2],
            drawn: None,
        };
        let person = points(&body(1.8), 0.0);
        let large = points(&body(LARGE_M + 1.0), 0.0);
        let legs: Vec<[f32; 3]> = large
            .iter()
            .filter(|(part, _)| matches!(part, Part::LeftLeg | Part::RightLeg))
            .map(|(_, at)| *at)
            .collect();
        check(
            person.len() == 1
                && large.len() == 4
                && legs.len() == 2
                && (legs[0][1] - legs[1][1]).abs() > 0.5,
            format!("person {person:?}, large {large:?}"),
        )
    }
}
