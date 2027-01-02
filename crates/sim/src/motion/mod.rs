//! The movement step: one tick of a player's or creature's box through the
//! level, in JA's units, from its command.
//!
//! A step reads the command's keys and angles, lets the saber's command
//! steps have their say, settles the box's height (crouched, rolling or
//! standing), finds the ground, moves the box on the ground or through the
//! air (friction, acceleration toward the keys, then a slide along whatever
//! it meets, climbing low steps), finds the ground again, runs the weapon
//! step and picks the legs' gait. Everything is deterministic `f32` work on
//! [`MotionState`], which the snapshot carries whole.
//!
//! The slide lives in `slide.rs`, the Force jump in `force_jump.rs`; the
//! animations (`anim.rs`), the weapon step (`weapon.rs`) and the saber's
//! moves (`saber.rs`) add their own methods to the step's working state,
//! [`Move`].

use crate::math::DetFloat as _;
pub mod anim;
mod force_jump;
mod slide;

use collision::{CollisionWorld, Contents, Extents, Shape};

use crate::input::{Command, buttons};
use crate::math::{self, Vec3, dot, length, mad, normalize, scale};
pub use anim::is_kick;
pub use anim::is_run;
pub use anim::{
    Anim, AnimDigests, AnimInfo, AnimTable, Part, clip_speed, clip_speed_with_rules, is_grapple,
    is_saber_swing_anim,
};
use anim::{Animator, Parts, play_flags};
pub(crate) use anim::{is_knockdown, roll_playing};
pub use sim_world::motion::{Arms, Other, gun_ready, gun_shot, shrugs_off_pain, tumbles};

pub use collision::UNIT;
pub use collision::player::{
    BASE_SPEED, GRAVITY, HALF_WIDTH, SOLE_Z, STAND_HEIGHT, STEP_HEIGHT, WALKABLE_NORMAL_Z,
};

pub use sim_world::motion::{
    CROUCH_EYE_HEIGHT, CROUCH_HEIGHT, EYE_HEIGHT, FRICTION, Ground, JUMP_SPEED, Jam, MotionState,
    events, motion_flags,
};

/// The most entities one step records as touched.
const TOUCH_LIMIT: usize = 32;

/// How far (units) a body moving at `speed` (units/s) on the ground slides
/// once nothing drives it: ground friction takes `FRICTION` of its speed a
/// second, of `STOP_SPEED` below that.
pub fn stopping_distance(speed: f32) -> f32 {
    stopping_distance_with_rules(speed, &rules::DEFAULTS)
}

/// [`stopping_distance`] reading friction parameters from `rules`.
pub fn stopping_distance_with_rules(speed: f32, rules: &rules::RuleBook) -> f32 {
    let friction = rules.movement.ground.friction;
    let stop_speed = rules.movement.ground.stop_speed;
    let slow = stop_speed / (2.0 * friction);
    if speed <= stop_speed {
        speed * speed / (2.0 * stop_speed * friction)
    } else {
        (speed - stop_speed) / friction + slow
    }
}
/// The view (degrees) a command's `angles` give with the state's `deltas`
/// added, the pitch held within the rulebook's tilt.
pub fn view_of(angles: [i16; 3], view_offset: [i16; 3]) -> [f32; 3] {
    view_of_with_rules(angles, view_offset, &rules::DEFAULTS)
}

/// [`view_of`] reading `movement.body.pitch_max` from `rules`.
pub fn view_of_with_rules(
    angles: [i16; 3],
    view_offset: [i16; 3],
    rules: &rules::RuleBook,
) -> [f32; 3] {
    let limit = rules.movement.body.pitch_max;
    std::array::from_fn(|axis| {
        let mut short = angles[axis].wrapping_add(view_offset[axis]);
        if axis == 0 {
            short = short.clamp(-limit, limit);
        }
        math::short_to_degrees(short)
    })
}

/// Turns the view of `ps` to the command's `angles`, with the pitch delta
/// pulled back so the view never tilts past the limit.
pub(crate) fn look_around(ps: &mut MotionState, angles: [i16; 3], rules: &rules::RuleBook) {
    let limit = rules.movement.body.pitch_max;
    let pitch = angles[0].wrapping_add(ps.view_offset[0]);
    if pitch > limit {
        ps.view_offset[0] = limit.wrapping_sub(angles[0]);
    } else if pitch < -limit {
        ps.view_offset[0] = (-limit).wrapping_sub(angles[0]);
    }
    ps.view = view_of_with_rules(angles, ps.view_offset, rules);
}

pub use sim_world::motion::{react, react_anew};

pub use sim_world::motion::begin_torso;

/// Holds `anim` through the next step as JA holds a hand extend (renewed
/// every frame with a one-millisecond timer): on the torso, or on the
/// whole body, over what plays. Its timer outlasts the step's timer drop
/// by a millisecond, so the move's own choice waits; the step after, it
/// plays again or lets go.
pub fn hold(ps: &mut MotionState, anims: &AnimTable, anim: Anim, whole_body: bool, msec: u32) {
    if anims.get(anim).missing() {
        return;
    }
    let animator = Animator {
        table: anims,
        sent_legs: ps.legs.anim,
        sent_torso: ps.torso.anim,
    };
    let parts = if whole_body {
        Parts::WHOLE
    } else {
        Parts::UPPER
    };
    animator.play(
        ps,
        parts,
        anim,
        play_flags::OVER_ANY | play_flags::HOLD_FULL,
    );
    let timer = i32::try_from(msec).unwrap_or(i32::MAX - 1) + 1;
    ps.torso.timer = timer;
    if whole_body {
        ps.legs.timer = timer;
    }
}

/// The entities a step touched, in the order met.
pub type Touches = Vec<u32>;

/// A trace in units.
struct Hit {
    fraction: f32,
    end: Vec3,
    normal: Vec3,
    /// The box started inside something and could not get out of it.
    all_solid: bool,
    /// The box started inside something, whether it got out or not.
    start_solid: bool,
    ground: Ground,
    contents: Contents,
}

/// The working state of one step: the player's state it changes, the
/// command as the step sees it, the box, and what the step has found so
/// far.
struct Move<'a, 'b> {
    ps: &'a mut MotionState,
    /// The step's command: the step changes it (a roll's keys, a spent
    /// jump, a dropped walk button).
    cmd: Command,
    /// The command as it came.
    raw: Command,
    /// The last command's angles, as the step found them
    /// (`MotionState::command_angles`). The step's camera turn runs from
    /// them to `raw`'s angles.
    angles_before: [i16; 3],
    arms: Option<&'a mut Arms<'b>>,
    animator: Animator<'a>,
    collision: &'a dyn CollisionWorld,
    rules: &'a rules::RuleBook,
    time_ms: u64,
    /// The step's length, clamped, in milliseconds and in seconds.
    ms: i32,
    seconds: f32,
    mins: Vec3,
    maxs: Vec3,
    /// On walkable ground this step.
    on_walkable: bool,
    /// The plane of the ground below, walkable or steep.
    ground_plane: Option<Vec3>,
    /// The box stands on a placeable's drawn shape that is not walkable
    /// (`slide::flank`) and not at its foot (`at_flank_foot`), such as on a
    /// heap's top it jumped onto or a crate's rim it landed on.
    on_shape: bool,
    /// The ground below is a flank (`slide::flank`) under any part of the
    /// box.
    ground_flank: bool,
    /// The speed the keys ask for at full tilt (units/s).
    speed: f32,
    /// The view's forward and right.
    view_forward: Vec3,
    view_right: Vec3,
    touches: Touches,
    /// The state as the step found it, before anything moved it.
    origin_before: Vec3,
    velocity_before: Vec3,
    /// The step's move ended where it began, and a sweep of it was all
    /// solid (`slide`). The body is held inside something it overlaps.
    trapped: bool,
    room: SearchedOnce,
    freed: SearchedOnce,
    /// What pulls at the body besides the gravity of the rulebook, in units per
    /// second squared (`move_body_with_rules`).
    pull: Vec3,
    /// How much speed that gives in this step, in whole units per second.
    gained: Vec3,
}

/// The world does not change within a step, and a body wedged in the level
/// searches the same spots at both of a step's ground checks.
#[derive(Default)]
struct SearchedOnce(Option<(BoxAt, Option<Vec3>)>);

#[derive(PartialEq, Clone, Copy)]
struct BoxAt([u32; 9]);

impl SearchedOnce {
    fn get_or(&mut self, key: BoxAt, search: impl FnOnce() -> Option<Vec3>) -> Option<Vec3> {
        match self.0 {
            Some((made, answer)) if made == key => answer,
            _ => {
                let answer = search();
                self.0 = Some((key, answer));
                answer
            }
        }
    }
}

/// One movement step of `msec` milliseconds ending at `time_ms`, against
/// `collision`, with the skeleton's animation lengths, and the weapon step
/// with `arms`; the entities it touched.
pub fn move_body(
    ps: &mut MotionState,
    command: &Command,
    msec: u32,
    time_ms: u64,
    collision: &dyn CollisionWorld,
    anims: &AnimTable,
    arms: Option<&mut Arms>,
) -> Touches {
    move_body_with_rules(
        ps,
        command,
        msec,
        time_ms,
        collision,
        anims,
        arms,
        &rules::DEFAULTS,
        [0.0; 3],
    )
}

/// [`move_body`] driven by a runtime [`rules::RuleBook`]. `pull` is what pulls at
/// the body besides the gravity of the rulebook, in units per second squared. In
/// a ship that speeds up, or in one with a weak gravity, there is such a pull.
#[allow(clippy::too_many_arguments)]
pub fn move_body_with_rules(
    ps: &mut MotionState,
    command: &Command,
    msec: u32,
    time_ms: u64,
    collision: &dyn CollisionWorld,
    anims: &AnimTable,
    arms: Option<&mut Arms>,
    rules: &rules::RuleBook,
    pull: Vec3,
) -> Touches {
    let mut step = Move::new(ps, command, msec, time_ms, (collision, anims), arms, rules);
    // Who is held in the air does not fall, so nothing else pulls at them either.
    if pull != [0.0; 3] && step.ps.gravity != 0.0 {
        step.pull = pull;
        step.gained = whole_gains(pull, step.ms, time_ms);
    }
    step.run();
    step.touches
}

/// The speed that `pull` gives in the step of `ms` milliseconds that ends at
/// `time_ms`, in whole units per second. A step rounds the speed to whole units, so
/// a weak pull would be lost if each step had its own share of it.
fn whole_gains(pull: Vec3, ms: i32, time_ms: u64) -> Vec3 {
    let before = time_ms.saturating_sub(u64::from(ms.unsigned_abs()));
    let [before, now] = [before, time_ms].map(|at| at as f64 / 1_000.0);
    pull.map(|part| {
        let until = |at: f64| (f64::from(part) * at).round();
        (until(now) - until(before)) as f32
    })
}

/// Whether a body is stuck where it stands: its box is all in `collision`'s
/// solid, and [`move_body`]'s searches find no free spot for it
/// (`room_nearby`, `free_spot`).
pub(crate) fn stuck(
    ps: &MotionState,
    collision: &dyn CollisionWorld,
    anims: &AnimTable,
    rules: &rules::RuleBook,
) -> bool {
    let mut ps = *ps;
    let command = Command::default();
    let step = Move::new(&mut ps, &command, 1, 0, (collision, anims), None, rules);
    step.probe_below().all_solid && step.room_nearby().is_none() && step.free_spot().is_none()
}

/// A step of a body KOTOR's walker moves (`walk::kotor_step`'s `stepped`):
/// it stands where the walker put it, on the floor, facing the step's way,
/// with the step's velocity and legs, the rest of `move_body`'s step run as
/// move_body runs it (the command's angles and saber moves, the timers, the
/// weapon and the torso's animations). Nothing is traced for the move, and
/// nothing is touched.
#[allow(clippy::too_many_arguments)]
pub fn carry(
    ps: &mut MotionState,
    command: &Command,
    msec: u32,
    time_ms: u64,
    collision: &dyn CollisionWorld,
    anims: &AnimTable,
    arms: Option<&mut Arms>,
    stepped: &crate::walk::Stepped,
) {
    carry_with_rules(
        ps,
        command,
        msec,
        time_ms,
        collision,
        anims,
        arms,
        stepped,
        &rules::DEFAULTS,
    );
}

/// [`carry`] driven by a runtime [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub fn carry_with_rules(
    ps: &mut MotionState,
    command: &Command,
    msec: u32,
    time_ms: u64,
    collision: &dyn CollisionWorld,
    anims: &AnimTable,
    arms: Option<&mut Arms>,
    stepped: &crate::walk::Stepped,
    rules: &rules::RuleBook,
) {
    Move::new(ps, command, msec, time_ms, (collision, anims), arms, rules).carried(stepped);
}

/// The world a walking body's step traces, as `world::movement` steps it.
/// A body walking a planned route (`routed`) passes through placeables'
/// drawn shapes and is stopped by the walls round their footprints
/// (`Masked::routed`), as KOTOR's walker meets only the walkmesh. A body
/// moved by its own keys whose box already stands in a shape passes
/// shapes, so it walks out on the floor rather than being lifted onto the
/// top. Any other body meets the shapes.
#[cfg(feature = "probes")]
pub fn walker_world<'a>(
    world: &'a dyn CollisionWorld,
    routed: bool,
    at: Vec3,
    maxs_z: f32,
) -> collision::Masked<'a> {
    walker_world_with_rules(world, routed, at, maxs_z, &rules::DEFAULTS)
}

pub(crate) fn walker_world_with_rules<'a>(
    world: &'a dyn CollisionWorld,
    routed: bool,
    at: Vec3,
    maxs_z: f32,
    rules: &rules::RuleBook,
) -> collision::Masked<'a> {
    if routed {
        collision::Masked::routed(world)
    } else if in_shape_with_rules(world, at, maxs_z, rules) {
        collision::Masked::new(world, Contents::SHAPE)
    } else {
        collision::Masked::new(world, Contents::NONE)
    }
}

pub(crate) fn body_box(maxs_z: f32) -> Extents {
    collision::player::body_extents(&rules::DEFAULTS, maxs_z)
}

/// Whether a standing body's box (its origin `at`, units, and its top
/// `maxs_z`) stands in a placeable's drawn shape (`Contents::SHAPE`).
pub(crate) fn in_shape(world: &dyn CollisionWorld, at: Vec3, maxs_z: f32) -> bool {
    in_shape_with_rules(world, at, maxs_z, &rules::DEFAULTS)
}

pub(crate) fn in_shape_with_rules(
    world: &dyn CollisionWorld,
    at: Vec3,
    maxs_z: f32,
    rules: &rules::RuleBook,
) -> bool {
    shape_within(world, at, maxs_z, 0.0, rules)
}

/// Whether a standing body's box (its origin `at`, units, and its top
/// `maxs_z`) stands clear of every placeable's drawn shape
/// (`Contents::SHAPE`) but has one within `margin` (units) of it on some
/// side (`Level::beside_shape`).
pub fn beside_shape(world: &dyn CollisionWorld, at: Vec3, maxs_z: f32, margin: f32) -> bool {
    shape_within(world, at, maxs_z, margin, &rules::DEFAULTS) && !in_shape(world, at, maxs_z)
}

/// Whether a placeable's drawn shape stands within `margin` (units) of a
/// standing body's box, or in it.
fn shape_within(
    world: &dyn CollisionWorld,
    at: Vec3,
    maxs_z: f32,
    margin: f32,
    rules: &rules::RuleBook,
) -> bool {
    let half = (rules.movement.body.half_width + margin) * UNIT;
    let extents = Extents {
        mins: [-half, -half, rules.movement.body.sole_z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    };
    let from = scale(at, UNIT);
    let trace = world.sweep(from, from, &Shape::Upright(extents), Contents::SHAPE);
    trace.start_solid || trace.all_solid
}

/// The four rolls, whatever their timers.
fn is_roll_anim(anim: Anim) -> bool {
    matches!(
        anim,
        Anim::BOTH_ROLL_F | Anim::BOTH_ROLL_B | Anim::BOTH_ROLL_L | Anim::BOTH_ROLL_R
    )
}

/// Which way keys `forward` and `right` push, in 45° steps to the left of
/// forward; `last` when no key is held (a pure sideways push left over
/// turns a step toward forward).
fn push_direction(forward: i8, right: i8, last: u8) -> u8 {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match (forward.cmp(&0), right.cmp(&0)) {
        (Greater, Equal) => 0,
        (Greater, Less) => 1,
        (Equal, Less) => 2,
        (Less, Less) => 3,
        (Less, Equal) => 4,
        (Less, Greater) => 5,
        (Equal, Greater) => 6,
        (Greater, Greater) => 7,
        (Equal, Equal) => match last {
            2 => 1,
            6 => 7,
            other => other,
        },
    }
}

impl<'a, 'b> Move<'a, 'b> {
    fn new(
        ps: &'a mut MotionState,
        command: &Command,
        msec: u32,
        time_ms: u64,
        (collision, anims): (&'a dyn CollisionWorld, &'a AnimTable),
        arms: Option<&'a mut Arms<'b>>,
        rules: &'a rules::RuleBook,
    ) -> Self {
        let msec = msec.clamp(1, 200) as i32;
        let animator = Animator {
            table: anims,
            sent_legs: ps.legs.anim,
            sent_torso: ps.torso.anim,
        };
        let half = rules.movement.body.half_width;
        let sole_z = rules.movement.body.sole_z;
        let maxs = [half, half, ps.maxs_z];
        Move {
            cmd: *command,
            raw: *command,
            angles_before: ps.command_angles,
            arms,
            animator,
            collision,
            rules,
            time_ms,
            ms: msec,
            seconds: (f64::from(msec) * 0.001) as f32,
            mins: [-half, -half, sole_z],
            maxs,
            on_walkable: false,
            ground_plane: None,
            on_shape: false,
            ground_flank: false,
            speed: 0.0,
            view_forward: [0.0; 3],
            view_right: [0.0; 3],
            touches: Vec::new(),
            origin_before: ps.origin,
            velocity_before: ps.velocity,
            trapped: false,
            room: SearchedOnce::default(),
            freed: SearchedOnce::default(),
            pull: [0.0; 3],
            gained: [0.0; 3],
            ps,
        }
    }
}

impl Move<'_, '_> {
    fn dead(&self) -> bool {
        self.ps.flags & motion_flags::DEAD != 0
    }

    /// Active `kjk_move_tick` output for this step, if any.
    #[inline]
    pub(super) fn motion_out(&self) -> Option<crate::hooks::MotionOut> {
        self.arms.as_deref().and_then(|arms| arms.motion_out)
    }

    /// The body's own gravity in this step, applying `MotionOut::gravity_permille`
    /// without mutating `ps.gravity` (which Force Grip also writes).
    #[inline]
    fn own_gravity(&self) -> f32 {
        match self.motion_out() {
            Some(mo) if mo.gravity_permille != 1000 => {
                self.ps.gravity * (mo.gravity_permille as f32 / 1000.0)
            }
            _ => self.ps.gravity,
        }
    }

    /// Effective gravity for this step: the body's own, less what pulls it up.
    #[inline]
    pub(super) fn effective_gravity(&self) -> f32 {
        self.own_gravity() - self.gained[2] / self.seconds
    }

    /// The pull moves the body along the floor, and off the floor when it is
    /// stronger than the gravity. Friction holds a body that stands on the
    /// ground against a weak one.
    fn be_pulled(&mut self) {
        for axis in 0..2 {
            self.ps.velocity[axis] += self.gained[axis];
        }
        if self.on_walkable && self.pull[2] > self.own_gravity() {
            self.leave_ground();
        }
    }

    /// The whole step, in its order.
    fn run(&mut self) {
        let dead = self.dead();
        self.ps.events = 0;
        if dead {
            // The dead keep only where they look.
            self.cmd = Command {
                angles: self.cmd.angles,
                aim: self.cmd.aim,
                ..Command::default()
            };
        }
        self.ps.command_angles = self.cmd.angles;
        self.ps.command_aim = self.cmd.aim;
        self.cmd.forward = self.cmd.forward.max(-127);
        self.cmd.right = self.cmd.right.max(-127);
        self.cmd.up = self.cmd.up.max(-127);

        let mut hold_view = !dead && self.weapon_keys();
        self.roll_keys();
        if !dead {
            hold_view |= self.special_move_keys();
        }
        self.set_step_speed();
        if hold_view {
            self.ps.set_view(self.ps.view);
        }
        let walk_axis = self.rules.movement.keys.walk_axis;
        if self.ps.flags & motion_flags::PACED == 0
            && (self.cmd.forward.unsigned_abs() > walk_axis
                || self.cmd.right.unsigned_abs() > walk_axis)
        {
            self.cmd.buttons &= !buttons::WALKING;
        }

        self.origin_before = self.ps.origin;
        self.velocity_before = self.ps.velocity;
        if !dead {
            self.turn_view();
        }
        let (forward, right, _) = math::angle_vectors(self.ps.view);
        (self.view_forward, self.view_right) = (forward, right);

        if self.cmd.up < self.rules.movement.keys.jump_axis {
            self.ps.flags &= !motion_flags::JUMP_PRESSED;
        }
        if self.cmd.forward < 0 {
            self.ps.flags |= motion_flags::RUNNING_BACK;
        } else if self.cmd.forward > 0 || self.cmd.right != 0 {
            self.ps.flags &= !motion_flags::RUNNING_BACK;
        }

        self.settle_height();
        self.find_ground();
        if self.ps.ground.is_some() {
            self.ps.takeoff_z = 0.0;
        }
        self.run_down_timers();
        if !dead && let Some(mo) = self.motion_out() {
            use crate::hooks::motion_out_flags;
            if mo.max_speed_permille != 1000 {
                self.speed *= mo.max_speed_permille as f32 / 1000.0;
            }
            for axis in 0..3 {
                self.ps.velocity[axis] += mo.impulse[axis] + mo.accel[axis] * self.seconds;
            }
            if mo.flags & motion_out_flags::LEAVE_GROUND != 0 && self.on_walkable {
                self.leave_ground();
                self.set_jump_start(self.ps.origin[2]);
            }
        }
        self.be_pulled();
        if dead {
            self.corpse_slide();
        }
        let start = self.ps.origin;
        if self.on_walkable {
            self.ground_move();
        } else {
            self.air_move();
        }
        self.trapped &= self.ps.origin == start;
        self.find_ground();

        if !dead {
            self.weapon_step();
            let suppress_footsteps = self.motion_out().is_some_and(|mo| {
                mo.flags & crate::hooks::motion_out_flags::SUPPRESS_FOOTSTEPS != 0
            });
            if !suppress_footsteps {
                self.footsteps();
            }
            if let Some(mo) = self.motion_out() {
                use crate::hooks::motion_out_flags;
                if mo.flags & motion_out_flags::SET_LEGS_ANIM != 0
                    && let Some(anim) = Anim::from_index(mo.legs_anim)
                {
                    self.animator
                        .play(self.ps, Parts::LOWER, anim, play_flags::OVER_ANY);
                }
                if mo.flags & motion_out_flags::SET_TORSO_ANIM != 0
                    && let Some(anim) = Anim::from_index(mo.torso_anim)
                {
                    self.animator
                        .play(self.ps, Parts::UPPER, anim, play_flags::OVER_ANY);
                }
            }
        } else if let Some(arms) = self.arms.as_mut() {
            // A dead body keeps no camera turn, so a body brought back to
            // life starts with no aim.
            arms.fighter.saber.turn = crate::combat::saber::duel::aim::Turn::NONE;
        }
        self.ps.velocity = self.ps.velocity.map(f32::round_ties_even);
        self.ps.maxs_z = self.maxs[2];
    }

    /// A roll steers itself: its own way at full tilt, nothing else held.
    fn roll_keys(&mut self) {
        let legs = self.ps.legs.anim;
        if !roll_playing(self.ps, legs) {
            return;
        }
        let (forward, right) = match legs {
            Anim::BOTH_ROLL_F => (127, 0),
            Anim::BOTH_ROLL_B => (-127, 0),
            Anim::BOTH_ROLL_R => (0, 127),
            Anim::BOTH_ROLL_L => (0, -127),
            _ => (self.cmd.forward, self.cmd.right),
        };
        (self.cmd.forward, self.cmd.right, self.cmd.up) = (forward, right, 0);
    }

    /// The step's speed: the body's run, slowed backward on the ground,
    /// as the saber allows, and a roll's own while one plays.
    fn set_step_speed(&mut self) {
        let mut speed = if self.floored() {
            0.0
        } else {
            self.ps.run_speed
        };
        if self.cmd.forward < 0
            && self.cmd.buttons & buttons::WALKING == 0
            && self.ps.ground.is_some()
        {
            speed *= self.rules.movement.ground.backward;
        }
        speed = self.saber_speed(speed);

        let rolls = &self.rules.movement.rolls;
        let legs = self.ps.legs;
        if roll_playing(self.ps, legs.anim) && speed > rolls.least_speed {
            let left = f64::from(legs.timer);
            let divisors = if legs.anim == Anim::BOTH_ROLL_B {
                rolls.back_divisors
            } else {
                rolls.forward_divisors
            };
            let divisor = if legs.timer > rolls.late_ms {
                divisors[0]
            } else {
                divisors[1]
            };
            speed = ((left / divisor) as f32).fmin(rolls.most_speed);
        }
        self.speed = speed;
    }

    /// The view from the command, the pitch delta pulled back so the view
    /// never tilts past the limit.
    fn turn_view(&mut self) {
        look_around(self.ps, self.cmd.angles, self.rules);
    }

    /// The landing or knockback hold runs down, and the parts' timers.
    fn run_down_timers(&mut self) {
        if self.ps.hold_ms != 0 {
            if self.ms >= self.ps.hold_ms {
                self.ps.flags &= !(motion_flags::LAND_HOLD | motion_flags::KNOCKBACK_HOLD);
                self.ps.hold_ms = 0;
            } else {
                self.ps.hold_ms -= self.ms;
            }
        }
        for part in [&mut self.ps.legs, &mut self.ps.torso] {
            if part.timer > 0 {
                part.timer = (part.timer - self.ms).max(0);
            }
        }
    }

    /// The footstep cycle moves on at `pace` a millisecond.
    fn advance_footsteps(&mut self, pace: f32) {
        let cycle = (f32::from(self.ps.footstep_cycle) + pace * self.ms as f32) as i32;
        self.ps.footstep_cycle = (cycle & 255) as u8;
    }

    /// Records an entity the step met.
    fn touch(&mut self, ground: Ground) {
        if let Ground::Entity(entity) = ground
            && self.touches.len() < TOUCH_LIMIT
            && !self.touches.contains(&entity)
        {
            self.touches.push(entity);
        }
    }

    /// `carry`'s step: `run`'s without the move, the ground's trace and
    /// the footsteps, the legs playing the walker's animation.
    fn carried(&mut self, stepped: &crate::walk::Stepped) {
        self.ps.events = 0;
        self.ps.command_angles = self.cmd.angles;
        self.ps.command_aim = self.cmd.aim;
        self.cmd.forward = self.cmd.forward.max(-127);
        self.cmd.right = self.cmd.right.max(-127);
        self.cmd.up = self.cmd.up.max(-127);
        let hold_view = self.weapon_keys() | self.special_move_keys();
        self.set_step_speed();
        if hold_view {
            self.ps.set_view(self.ps.view);
        }
        self.turn_view();
        self.ps.face(stepped.yaw);
        let (forward, right, _) = math::angle_vectors(self.ps.view);
        (self.view_forward, self.view_right) = (forward, right);
        if self.cmd.up < self.rules.movement.keys.jump_axis {
            self.ps.flags &= !motion_flags::JUMP_PRESSED;
        }
        self.ps.flags &= !motion_flags::RUNNING_BACK;
        self.origin_before = self.ps.origin;
        self.velocity_before = self.ps.velocity;
        self.ps.origin = stepped.origin;
        self.ps.velocity = stepped.velocity;
        self.ps.ground = Some(Ground::World);
        self.ps.takeoff_z = 0.0;
        self.on_walkable = true;
        self.run_down_timers();
        self.weapon_step();
        self.animator
            .play(self.ps, Parts::LOWER, stepped.legs, play_flags::WHEN_FREE);
        match stepped.legs {
            Anim::BOTH_WALK1 => self.advance_footsteps(self.rules.movement.footsteps.cycle[0]),
            Anim::BOTH_RUN1 => self.advance_footsteps(self.rules.movement.footsteps.cycle[1]),
            _ => self.ps.footstep_cycle = 0,
        }
        // Whole units, as JA sends them; the weapon's hops carry it not.
        self.ps.velocity = stepped.velocity.map(f32::round_ties_even);
        self.ps.flags |= motion_flags::CARRIED;
        self.ps.maxs_z = self.maxs[2];
    }

    /// A box trace in units, converted at the collision boundary. The
    /// body's own box goes round across (`Shape::Upright`): KOTOR tests a
    /// creature's move by its personal space across its way, whichever way
    /// it goes, where JA's square box reaches √2 of its half-size into a
    /// diagonal wall (Khoonda's office joins its hall by a diagonal channel
    /// a box could not pass).
    fn trace_masked(&self, start: Vec3, end: Vec3, mins: Vec3, maxs: Vec3, mask: Contents) -> Hit {
        let metres = |v: Vec3| scale(v, UNIT);
        let extents = Extents {
            mins: metres(mins),
            maxs: metres(maxs),
        };
        let shape = if mins == self.mins && maxs == self.maxs {
            Shape::Upright(extents)
        } else {
            Shape::Box(extents)
        };
        let trace = self
            .collision
            .sweep(metres(start), metres(end), &shape, mask);
        let end = if trace.all_solid || trace.fraction <= 0.0 {
            start
        } else if trace.fraction >= 1.0 {
            end
        } else {
            std::array::from_fn(|i| start[i] + trace.fraction * (end[i] - start[i]))
        };
        Hit {
            fraction: trace.fraction,
            end,
            normal: trace.plane.normal,
            all_solid: trace.all_solid,
            start_solid: trace.start_solid,
            ground: trace.entity.map_or(Ground::World, Ground::Entity),
            contents: trace.contents,
        }
    }

    fn trace(&self, start: Vec3, end: Vec3, mins: Vec3, maxs: Vec3) -> Hit {
        self.trace_masked(start, end, mins, maxs, Contents::PLAYER_SOLID)
    }

    // --- The box's height -------------------------------------------------

    /// Whether the box could stand up here: nine thin slabs over its top,
    /// each swept up to standing height, all get through.
    fn room_to_stand(&self) -> bool {
        let body = &self.rules.movement.body;
        let inset = body.half_width - 5.0;
        let cells = [-inset, 0.0, inset];
        let o = self.ps.origin;
        let (slab_mins, slab_maxs) = ([-5.0, -5.0, -2.5], [5.0, 5.0, 0.0]);
        cells.iter().all(|&x| {
            cells.iter().all(|&y| {
                let from = [x + o[0], y + o[1], self.maxs[2] + o[2]];
                let to = [x + o[0], y + o[1], body.stand_height + o[2]];
                let hit = self.trace(from, to, slab_mins, slab_maxs);
                !hit.all_solid && hit.fraction >= 1.0
            })
        })
    }

    /// The box for this step: rolling, crouched or standing, and the eyes'
    /// height with it.
    fn settle_height(&mut self) {
        let body = &self.rules.movement.body;
        self.mins = [-body.half_width, -body.half_width, body.sole_z];
        if roll_playing(self.ps, self.ps.legs.anim) {
            self.maxs[2] = body.crouch_height;
            self.ps.eye_height = body.eye_height;
            self.ps.flags &= !motion_flags::DUCKED;
            self.ps.flags |= motion_flags::ROLLING;
            return;
        }
        if self.ps.flags & motion_flags::ROLLING != 0 {
            if self.room_to_stand() {
                self.maxs[2] = body.stand_height;
                self.ps.flags &= !motion_flags::ROLLING;
            }
        } else if self.cmd.up < 0 || self.floored() {
            self.ps.flags |= motion_flags::DUCKED;
        } else if self.ps.ducked() && self.room_to_stand() {
            self.maxs[2] = body.stand_height;
            self.ps.flags &= !motion_flags::DUCKED;
        }
        let (top, eyes) = if self.ps.ducked() {
            (body.crouch_height, body.crouch_eye_height)
        } else if self.ps.flags & motion_flags::ROLLING != 0 {
            (body.crouch_height, body.eye_height)
        } else {
            (body.stand_height, body.eye_height)
        };
        self.maxs[2] = top;
        self.ps.eye_height = eyes;
    }

    // --- The ground -------------------------------------------------------

    /// The box a quarter unit down from where it stands.
    fn probe_below(&self) -> Hit {
        let o = self.ps.origin;
        self.trace(o, [o[0], o[1], o[2] - 0.25], self.mins, self.maxs)
    }

    fn leave_ground(&mut self) {
        self.ps.ground = None;
        self.ground_plane = None;
        self.on_walkable = false;
        self.on_shape = false;
        self.ground_flank = false;
    }

    fn box_at(&self) -> BoxAt {
        let mut key = [0; 9];
        let all = self.ps.origin.iter().chain(&self.mins).chain(&self.maxs);
        for (slot, value) in key.iter_mut().zip(all) {
            *slot = value.to_bits();
        }
        BoxAt(key)
    }

    /// Whether the box is wedged in the level, as the ground probe `hit`
    /// found it. A probe that cannot get out of what it starts in is
    /// wedged. A probe that starts inside something and gets out is wedged
    /// only when the step's move could not get out either (`trapped`). A
    /// body whose head is less than a quarter unit inside a ceiling is such
    /// a box. Its ground probe gets out under the ceiling, but its fall each
    /// step is all solid, and the slide stops that fall. A Force jump up
    /// into the arched ceiling of the Ebon Hawk's corridor in KOTOR 2 left a
    /// body hanging there for good (bug report of 2026-12-17). A body that
    /// overlaps something and still moves out of it is not wedged.
    fn wedged(&self, hit: &Hit) -> bool {
        hit.all_solid || (self.trapped && hit.start_solid)
    }

    /// Finds what the box stands on, landing it when it comes down. A box
    /// wedged in the level (`wedged`) is moved to a spot within a unit
    /// where it fits (`room_nearby`), else to the nearest free spot
    /// (`free_spot`). A trapped body with no free spot near is left as it
    /// was.
    fn find_ground(&mut self) {
        let mut hit = self.probe_below();
        if self.wedged(&hit)
            && let Some(spot) = self.room_nearby_once()
            && spot != self.ps.origin
        {
            self.ps.origin = spot;
            hit = self.probe_below();
        }

        if self.wedged(&hit) && self.room_nearby_once().is_none() {
            let freed = self.free_spot_once();
            if let Some(spot) = freed {
                self.ps.origin = spot;
            }
            if hit.all_solid || freed.is_some() {
                self.leave_ground();
                return;
            }
        }
        if hit.fraction == 1.0 {
            self.ground_missed();
            self.ground_plane = None;
            self.on_walkable = false;
            self.on_shape = false;
            self.ground_flank = false;
            return;
        }
        self.ground_flank = slide::flank(hit.contents);
        self.on_shape = self.ground_flank && !self.at_flank_foot(self.ps.origin);
        let velocity = self.ps.velocity;
        if velocity[2] > 0.0 && dot(velocity, hit.normal) > self.rules.movement.air.thrown_off {
            // A finisher's throw, or a bare-handed split kick's hop, flies in
            // its own clip.
            let thrown = anim::is_grapple(self.ps.legs.anim) || self.bare_kicking();
            if !thrown && self.cmd.forward >= 0 {
                self.animator.legs_now(self.ps, Anim::BOTH_JUMP1);
                self.ps.flags &= !motion_flags::JUMPED_BACK;
            } else if !thrown {
                self.animator.legs_now(self.ps, Anim::BOTH_JUMPBACK1);
                self.ps.flags |= motion_flags::JUMPED_BACK;
            }
            self.leave_ground();
            return;
        }
        if hit.normal[2] < self.rules.movement.ground.walkable_normal_z && !self.crevice(hit.normal)
        {
            self.ps.ground = None;
            self.on_walkable = false;
            self.ground_plane = Some(hit.normal);
            return;
        }

        self.ground_plane = Some(hit.normal);
        self.on_walkable = true;
        if self.ps.ground.is_none() {
            self.land();
            let suppress_hold = self.motion_out().is_some_and(|mo| {
                mo.flags & crate::hooks::motion_out_flags::SUPPRESS_FALL_HOLD != 0
            });
            if !suppress_hold && self.velocity_before[2] < self.rules.movement.landing.hold_speed {
                self.ps.flags |= motion_flags::LAND_HOLD;
                self.ps.hold_ms = self.rules.movement.landing.hold_ms;
            }
        }
        self.ps.ground = Some(hit.ground);
        self.touch(hit.ground);
    }

    /// Nothing under the box: a fall starts, with its legs when it walked
    /// off a real drop.
    fn ground_missed(&mut self) {
        let stood = self.ps.ground.is_some();
        if stood || !self.ps.in_air_anim {
            let o = self.ps.origin;
            let drop = [o[0], o[1], o[2] - self.rules.movement.landing.fall_drop];
            if self.trace(o, drop, self.mins, self.maxs).fraction == 1.0 {
                if stood {
                    self.fall_legs();
                }
                self.ps.in_air_anim = true;
            }
        }
        if anim::roll_spent(self.ps, self.ps.legs.anim) {
            self.animator.play(
                self.ps,
                Parts::WHOLE,
                Anim::BOTH_INAIR1,
                play_flags::OVER_ANY | play_flags::HOLD_FULL,
            );
            self.ps.in_air_anim = true;
        }
        self.ps.ground = None;
    }

    /// Whether the legs play a kick of a character with bare hands, whose
    /// split kick hops (`duel::kicks::SPLIT_LIFT`) and keeps its clip in the
    /// air and as it lands. A kick with a weapon falls and lands as JA's.
    fn bare_kicking(&self) -> bool {
        anim::is_kick(self.ps.legs.anim) && self.arms.as_deref().is_some_and(|arms| arms.kit.bare)
    }

    /// The legs for leaving the ground without a jump.
    fn fall_legs(&mut self) {
        if self.bare_kicking() && self.ps.legs.timer > 0 {
            return;
        }
        if self.ps.velocity[2] <= 0.0 && self.ps.flags & motion_flags::JUMP_PRESSED == 0 {
            self.animator.play(
                self.ps,
                Parts::LOWER,
                Anim::BOTH_INAIR1,
                play_flags::WHEN_FREE,
            );
            self.ps.flags &= !motion_flags::JUMPED_BACK;
        } else if self.cmd.forward >= 0 {
            self.animator.play(
                self.ps,
                Parts::LOWER,
                Anim::BOTH_JUMP1,
                play_flags::OVER_ANY,
            );
            self.ps.flags &= !motion_flags::JUMPED_BACK;
        } else {
            self.animator.play(
                self.ps,
                Parts::LOWER,
                Anim::BOTH_JUMPBACK1,
                play_flags::OVER_ANY,
            );
            self.ps.flags |= motion_flags::JUMPED_BACK;
        }
    }

    /// Touching down: how hard, the landing's legs, a roll out of it when
    /// crouched, and the event.
    fn land(&mut self) {
        let landing = &self.rules.movement.landing;

        // The speed at the instant of touchdown, from the fall this step.
        let rise = self.ps.origin[2] - self.origin_before[2];
        let v0 = self.velocity_before[2];
        let g = -self.effective_gravity();
        let impact = if g >= -1e-3 {
            v0
        } else {
            let half = g / 2.0;
            let disc = v0 * v0 - 4.0 * half * -rise;
            if disc < 0.0 {
                self.ps.in_air_anim = false;
                return;
            }
            let t = (-v0 - disc.sqrt()) / (2.0 * half);
            v0 + t * g
        };
        let mut severity = (f64::from(impact * impact) * 0.0001) as f32;
        if self.ps.ducked() {
            severity *= landing.crouched;
        }

        let rolling = roll_playing(self.ps, self.ps.legs.anim);
        // A special jump's legs still playing land in their own clip (JA
        // sets the landing's timer only on legs that can be cut).
        let legs = self.ps.legs;
        let held = (anim::in_special_jump(legs.anim)
            || anim::is_grapple(legs.anim)
            || self.bare_kicking())
            && legs.timer > 0;
        if !rolling && !held && self.ps.in_air_anim {
            let anim = if self.ps.flags & motion_flags::JUMPED_BACK != 0 {
                Anim::BOTH_LANDBACK1
            } else {
                Anim::BOTH_LAND1
            };
            self.animator.legs_now(self.ps, anim);
            self.ps.legs.timer = landing.timer;
        }
        self.ps.in_air_anim = false;
        if severity < landing.soft {
            return;
        }

        let mut rolled = false;
        if self.ps.ducked() && severity >= landing.roll && !rolling {
            if anim::roll_spent(self.ps, self.ps.legs.anim) {
                self.ps.legs.timer = 0;
                self.ps.legs.anim = Anim::BOTH_STAND1;
                self.animator.play(
                    self.ps,
                    Parts::WHOLE,
                    Anim::BOTH_LAND1,
                    play_flags::OVER_ANY | play_flags::HOLD_FULL,
                );
                self.ps.legs.timer = landing.timer;
            } else if let Some(roll) = self.keyed_roll() {
                self.start_roll(roll);
                rolled = true;
            }
        }
        let suppress_fall = self
            .motion_out()
            .is_some_and(|mo| mo.flags & crate::hooks::motion_out_flags::SUPPRESS_FALL_EVENT != 0);
        self.ps.events |= if rolled {
            events::ROLL
        } else if severity > landing.hurt && !suppress_fall {
            events::FALL
        } else {
            events::LAND
        };
        self.ps.velocity[2] = 0.0;
        self.ps.footstep_cycle = 0;
    }

    /// Whether the box on steep ground of `normal` has no way down it (a
    /// sharp crevice, its other side in the way): it stands there rather
    /// than hang in the air for good, a jump never landing (a backflip into
    /// a cleft of the Sand People's enclave on Tatooine; up the Ebon Hawk's
    /// ramp, steeper than walkable ground, from its foot). Only a body
    /// standing still or heading up the slope: one going across or down it
    /// slides off and lands (HK-47 crossing a bevel in the Leviathan's
    /// medical bay, else stood on it for good).
    fn crevice(&self, normal: Vec3) -> bool {
        // Down the slope: gravity less its part into the plane.
        let down = [
            normal[0] * normal[2],
            normal[1] * normal[2],
            normal[2] * normal[2] - 1.0,
        ];
        let slope = length(down);
        if slope < 1e-3 {
            return false;
        }
        let (f, r) = (f32::from(self.cmd.forward), f32::from(self.cmd.right));
        let wish = [
            self.view_forward[0] * f + self.view_right[0] * r,
            self.view_forward[1] * f + self.view_right[1] * r,
        ];
        // Up the slope (within `CREVICE_HEADING` of straight up it), or
        // standing still.
        let fine = &self.rules.movement.fine;
        let wished = math::flat_length([wish[0], wish[1], 0.0]);
        let level = math::flat_length([down[0], down[1], 0.0]);
        if wished > 0.0
            && level > 1e-3
            && -(wish[0] * down[0] + wish[1] * down[1]) < fine.crevice_heading * wished * level
        {
            return false;
        }
        let o = self.ps.origin;
        let end = mad(o, fine.crevice_units / slope, down);
        self.trace(o, end, self.mins, self.maxs).fraction < fine.crevice_free
    }

    fn room_nearby_once(&mut self) -> Option<Vec3> {
        let key = self.box_at();
        let mut room = std::mem::take(&mut self.room);
        let found = room.get_or(key, || self.room_nearby());
        self.room = room;
        found
    }

    fn free_spot_once(&mut self) -> Option<Vec3> {
        let key = self.box_at();
        let mut freed = std::mem::take(&mut self.freed);
        let found = freed.get_or(key, || self.free_spot());
        self.freed = freed;
        found
    }

    fn fits(&self, spot: Vec3) -> bool {
        let at = scale(spot, UNIT);
        let extents = Extents {
            mins: scale(self.mins, UNIT),
            maxs: scale(self.maxs, UNIT),
        };
        self.collision
            .fits(at, &Shape::Upright(extents), Contents::PLAYER_SOLID)
    }

    /// The first of the 27 spots within a unit of the origin on each axis
    /// (the origin among them) where the box fits (JA only checks for one:
    /// a body with room so near is left where it is).
    fn room_nearby(&self) -> Option<Vec3> {
        const NUDGES: [f32; 3] = [-1.0, 0.0, 1.0];
        let o = self.ps.origin;
        NUDGES.iter().find_map(|&dx| {
            NUDGES.iter().find_map(|&dy| {
                NUDGES.iter().find_map(|&dz| {
                    let spot = [o[0] + dx, o[1] + dy, o[2] + dz];
                    self.fits(spot).then_some(spot)
                })
            })
        })
    }

    /// Where a body wedged into the level is put when no spot within a unit
    /// has room for it (a blow on the Star Forge's second deck): the nearest
    /// spot the box fits at and the body's middle reaches (`reaches`), out
    /// from the origin in rings of `unbury_step` units to `unbury_reach`,
    /// sixteen ways round. The spot is level with the body or up to a step
    /// higher. When there is none, it is up to a step lower, straight down
    /// first, so a body wedged into a ceiling is freed under it. A body
    /// whose middle is shut in, such as inside a ramp's drawn shell, reaches
    /// no spot. It is put at the nearest spot level with it or up to a step
    /// higher where its box fits, on its own side of the walkmesh's edge
    /// (`crosses_edge`).
    fn free_spot(&self) -> Option<Vec3> {
        let step_height = self.rules.movement.body.step_height;
        let level_or_up = [0.0, step_height / 2.0, step_height];
        let dirs: [(f32, f32); 16] = std::array::from_fn(|k| math::sin_cos_deg(k as f32 * 22.5));
        let mut first_fit = None;
        if let Some(spot) = self.free_spot_by(1, &level_or_up, &dirs, Some(&mut first_fit)) {
            return Some(spot);
        }
        self.free_spot_by(0, &[-step_height / 2.0, -step_height], &dirs, None)
            .or(first_fit)
    }

    /// `free_spot`'s search from ring `first` out, trying the heights
    /// `rises` over the origin at each spot round a ring. Ring 0 is the
    /// origin itself, one spot. Returns the first spot where the box fits and
    /// the body's middle reaches (`reaches`); when `first_fit` is given, also
    /// records the earliest fitting spot for the unreachable fallback.
    fn free_spot_by(
        &self,
        first: usize,
        rises: &[f32],
        dirs: &[(f32, f32); 16],
        mut first_fit: Option<&mut Option<Vec3>>,
    ) -> Option<Vec3> {
        let fine = &self.rules.movement.fine;
        let o = self.ps.origin;
        let rings = (fine.unbury_reach / fine.unbury_step) as usize;
        for ring in first..=rings {
            let r = ring as f32 * fine.unbury_step;
            let ways = if ring == 0 { 1 } else { 16 };
            for &(sin, cos) in &dirs[..ways] {
                for &dz in rises {
                    let spot = [o[0] + r * cos, o[1] + r * sin, o[2] + dz];
                    if self.fits(spot) {
                        if let Some(slot) = first_fit.as_deref_mut()
                            && slot.is_none()
                            && !self.crosses_edge(spot)
                        {
                            *slot = Some(spot);
                        }
                        if self.reaches(spot) {
                            return Some(spot);
                        }
                    }
                }
            }
        }
        None
    }

    /// Whether the body's middle gets from the origin to `spot` in a
    /// straight line through nothing solid. A spot behind a wall, a floor or
    /// a ceiling is out of the body's reach however near it is and however
    /// much room it has, such as the hollow between a room's drawn walls and
    /// the rooms beside it. Other bodies are not in the way.
    fn reaches(&self, spot: Vec3) -> bool {
        let solid = Contents(Contents::PLAYER_SOLID.0 & !Contents::BODY.0);
        let hit = self.trace_masked(self.ps.origin, spot, [0.0; 3], [0.0; 3], solid);
        !hit.all_solid && hit.fraction >= 1.0
    }

    /// Whether a wall of the walkmesh's edge stands between the origin and
    /// `spot`. That wall is thinner than the search's reach, and beyond it
    /// is no floor: a body freed past a window of TSL's Citadel Station
    /// stood outside the station and could not come back in.
    fn crosses_edge(&self, spot: Vec3) -> bool {
        let edge = Contents(Contents::WALK_CLIP.0);
        let hit = self.trace_masked(self.ps.origin, spot, [0.0; 3], [0.0; 3], edge);
        hit.all_solid || hit.fraction < 1.0
    }

    // --- Moving -----------------------------------------------------------

    /// A corpse on the ground slows by a fixed amount each step.
    fn corpse_slide(&mut self) {
        if !self.on_walkable {
            return;
        }
        let mut way = self.ps.velocity;
        let speed = normalize(&mut way) - self.rules.movement.ground.dead_slow;
        self.ps.velocity = if speed <= 0.0 {
            [0.0; 3]
        } else {
            scale(way, speed)
        };
    }

    fn friction(&mut self) {
        let ground = &self.rules.movement.ground;
        let mut measured = self.ps.velocity;
        if self.on_walkable {
            measured[2] = 0.0;
        }
        let speed = length(measured);
        if speed < ground.still_below {
            self.ps.velocity[0] = 0.0;
            self.ps.velocity[1] = 0.0;
            return;
        }
        let drop = if self.on_walkable && self.ps.flags & motion_flags::KNOCKBACK_HOLD == 0 {
            let control = if speed < ground.stop_speed {
                ground.stop_speed
            } else {
                speed
            };
            control * ground.friction * self.seconds
        } else {
            0.0
        };
        let factor = (speed - drop).fmax(0.0) / speed;
        self.ps.velocity = scale(self.ps.velocity, factor);
    }

    /// Gathers speed toward `way` up to `wanted` at `rate`.
    fn accelerate(&mut self, way: Vec3, wanted: f32, rate: f32) {
        let current = dot(self.ps.velocity, way);
        let add = wanted - current;
        if add <= 0.0 {
            return;
        }
        let amount = (rate * self.seconds * wanted).fmin(add);
        self.ps.velocity = mad(self.ps.velocity, amount, way);
    }

    /// How much of the step's speed the keys ask for, per unit of the key
    /// vector.
    fn key_scale(&self) -> f32 {
        let f = i32::from(self.cmd.forward);
        let r = i32::from(self.cmd.right);
        let most = f.abs().max(r.abs());
        if most == 0 {
            return 0.0;
        }
        let total = f64::from((f * f + r * r) as f32).sqrt() as f32;
        (f64::from(self.speed * most as f32) / (127.0 * f64::from(total))) as f32
    }

    /// The wanted direction and speed for the keys along `forward` and
    /// `right`, flattened when `flat`.
    fn wanted(&self, forward: Vec3, right: Vec3, flat: bool) -> (Vec3, f32) {
        let (f, r) = (f32::from(self.cmd.forward), f32::from(self.cmd.right));
        let mut keys: Vec3 = std::array::from_fn(|i| forward[i] * f + right[i] * r);
        if flat {
            keys[2] = 0.0;
        }
        let length = normalize(&mut keys);
        (keys, length * self.key_scale())
    }

    fn note_push_direction(&mut self) {
        self.ps.push_dir = push_direction(self.cmd.forward, self.cmd.right, self.ps.push_dir);
    }

    /// Moving on walkable ground.
    fn ground_move(&mut self) {
        let ground = &self.rules.movement.ground;

        if self.jump_check() {
            self.air_move();
            return;
        }
        self.friction();
        self.note_push_direction();

        let plane = self.walking_plane().unwrap_or([0.0, 0.0, 1.0]);
        let along = |v: Vec3| {
            let mut v = self.along_plane([v[0], v[1], 0.0], plane);
            normalize(&mut v);
            v
        };
        let (forward, right) = (along(self.view_forward), along(self.view_right));
        let (way, mut wanted) = self.wanted(forward, right, false);

        let slow = self.speed * ground.duck_scale;
        let rising_from_roll =
            self.ps.flags & motion_flags::ROLLING != 0 && !is_roll_anim(self.ps.legs.anim);
        if (self.ps.ducked() || rising_from_roll) && wanted > slow {
            wanted = slow;
        }

        let knocked_back = self.ps.flags & motion_flags::KNOCKBACK_HOLD != 0;
        let rate = if knocked_back {
            self.rules.movement.air.air_accelerate
        } else if self.ps.flags & motion_flags::PACED != 0 && wanted > 0.0 {
            ground.accelerate * (ground.stop_speed / wanted).fmax(1.0)
        } else {
            ground.accelerate
        };
        self.accelerate(way, wanted, rate);
        if knocked_back {
            self.ps.velocity[2] -= self.ps.gravity * self.seconds;
        }

        // Come straight down (a walker's stop a little above the floor): it
        // has landed. Turned along the ground its fall would go straight back
        // up (the plane's overclip leaves a little of it, whose way is up),
        // and it would hop where it stands.
        if self.ps.velocity[0] == 0.0 && self.ps.velocity[1] == 0.0 && self.ps.velocity[2] <= 0.0 {
            self.ps.velocity[2] = 0.0;
            return;
        }

        // Keep the speed, turned along the ground.
        let speed = length(self.ps.velocity);
        let mut velocity = self.along_plane(self.ps.velocity, plane);
        normalize(&mut velocity);
        self.ps.velocity = scale(velocity, speed);

        if self.ps.velocity[0] == 0.0 && self.ps.velocity[1] == 0.0 {
            return;
        }
        self.climbing_slide(false);
    }

    /// Moving through the air (or down steep ground).
    fn air_move(&mut self) {
        self.jump_check();
        self.friction();
        self.note_push_direction();

        let flat = |v: Vec3| {
            let mut v = [v[0], v[1], 0.0];
            normalize(&mut v);
            v
        };
        let (forward, right) = (flat(self.view_forward), flat(self.view_right));
        let (way, wanted) = self.wanted(forward, right, true);
        let air_accel = match self.motion_out() {
            Some(mo) if mo.air_accel_permille != 1000 => {
                self.rules.movement.air.air_accelerate * (mo.air_accel_permille as f32 / 1000.0)
            }
            _ => self.rules.movement.air.air_accelerate,
        };
        self.accelerate(way, wanted, air_accel);
        if let Some(plane) = self.ground_plane {
            self.ps.velocity = self.along_plane(self.ps.velocity, plane);
        }
        self.climbing_slide(true);
    }

    // --- Jumping ----------------------------------------------------------

    /// Starts a jump when the keys ask for one; true when one started.
    fn jump_check(&mut self) -> bool {
        if self.floored() || self.floor_anim_held() || roll_playing(self.ps, self.ps.legs.anim) {
            return false;
        }
        let suppress_force_jump = self
            .motion_out()
            .is_some_and(|mo| mo.flags & crate::hooks::motion_out_flags::SUPPRESS_FORCE_JUMP != 0);
        if !suppress_force_jump && self.force_jump() {
            return false;
        }
        let jump_axis = self.rules.movement.keys.jump_axis;
        if self.cmd.up < jump_axis && self.ps.ground.is_some() {
            return false;
        }
        if self.ps.flags & motion_flags::JUMP_PRESSED != 0 {
            self.cmd.up = 0;
            return false;
        }
        if self.ps.ground.is_none() {
            return false;
        }
        if self.cmd.up > 0 {
            self.ps.velocity[2] = self.rules.movement.air.jump_speed;
        }
        self.ground_plane = None;
        self.on_walkable = false;
        self.ps.flags |= motion_flags::JUMP_PRESSED;
        self.ps.ground = None;
        self.set_jump_start(self.ps.origin[2]);
        self.ps.events |= events::JUMP;
        self.jump_legs();
        true
    }

    /// Notes the height a jump leaves from (never exactly 0.0, which reads
    /// as no jump).
    pub(super) fn set_jump_start(&mut self, z: f32) {
        self.ps.take_off_at(z);
    }

    fn jump_legs(&mut self) {
        let (forward, right) = (self.cmd.forward, self.cmd.right);
        let anim = if forward > 0 {
            Anim::BOTH_JUMP1
        } else if forward < 0 {
            Anim::BOTH_JUMPBACK1
        } else if right > 0 {
            Anim::BOTH_JUMPRIGHT1
        } else if right < 0 {
            Anim::BOTH_JUMPLEFT1
        } else {
            Anim::BOTH_JUMP1
        };
        if forward < 0 {
            self.ps.flags |= motion_flags::JUMPED_BACK;
        } else {
            self.ps.flags &= !motion_flags::JUMPED_BACK;
        }
        self.animator
            .play(self.ps, Parts::LOWER, anim, play_flags::OVER_ANY);
    }

    // --- Rolls ------------------------------------------------------------

    /// The roll the keys ask for, if there is room to roll that way.
    fn keyed_roll(&self) -> Option<Anim> {
        let room = self.rules.movement.rolls.room;
        let (forward, right, _) = math::angle_vectors([0.0, self.ps.view[1], 0.0]);
        let (roll, way, reach) = if self.cmd.forward != 0 {
            if self.ps.flags & motion_flags::RUNNING_BACK != 0 {
                (Anim::BOTH_ROLL_B, forward, -room)
            } else {
                (Anim::BOTH_ROLL_F, forward, room)
            }
        } else if self.cmd.right > 0 {
            (Anim::BOTH_ROLL_R, right, room)
        } else if self.cmd.right < 0 {
            (Anim::BOTH_ROLL_L, right, -room)
        } else {
            return None;
        };
        let mins = [
            self.mins[0],
            self.mins[1],
            self.mins[2] + self.rules.movement.body.step_height,
        ];
        let maxs = [
            self.maxs[0],
            self.maxs[1],
            self.rules.movement.body.crouch_height,
        ];
        let o = self.ps.origin;
        let hit = self.trace_masked(o, mad(o, reach, way), mins, maxs, Contents::SOLID);
        (hit.fraction >= 1.0).then_some(roll)
    }

    fn start_roll(&mut self, roll: Anim) {
        self.ps.legs.timer = 0;
        self.ps.legs.anim = Anim::BOTH_STAND1;
        self.animator.play(
            self.ps,
            Parts::WHOLE,
            roll,
            play_flags::OVER_ANY | play_flags::HOLD_FULL,
        );
    }

    // --- The legs' gait ---------------------------------------------------

    /// The legs' animation for how the body moves, and the footstep cycle.
    fn footsteps(&mut self) {
        let footsteps = &self.rules.movement.footsteps;
        let cycle = footsteps.cycle;

        let legs = self.ps.legs.anim;
        let keyed = self.cmd.forward != 0 || self.cmd.right != 0;
        let walk_held = self.cmd.buttons & buttons::WALKING != 0;
        let rolling = self.ps.flags & motion_flags::ROLLING != 0;
        let running = keyed && !walk_held && !self.ps.ducked() && !rolling;
        let set = if sim_world::motion::gait_overrides(legs, running) {
            play_flags::WHEN_FREE | play_flags::OVER_ANY
        } else {
            play_flags::WHEN_FREE
        };
        let v = self.ps.velocity;
        let flat_speed = f64::from(v[0] * v[0] + v[1] * v[1]).sqrt() as f32;

        if self.spinning_attack() && !keyed {
            self.animator.legs_next(self.ps, self.ps.torso.anim);
            self.advance_footsteps(cycle[0]);
            return;
        }
        if self.ps.ground.is_none() {
            return;
        }
        if !keyed {
            if flat_speed < footsteps.still_below {
                self.ps.footstep_cycle = 0;
                if self.ps.ducked() || rolling {
                    self.crouch_in(Anim::BOTH_CROUCH1IDLE, set);
                } else if !self.slope_stance() {
                    let stand = self.saber_stand().unwrap_or(Anim::BOTH_STAND1);
                    let stand = self.slope_return(stand);
                    self.animator.legs_next(self.ps, stand);
                }
            }
            return;
        }

        let pace = if self.ps.ducked() {
            if !self.roll_from_crouch(legs, v) {
                self.crouched_walk(set);
            }
            cycle[2]
        } else if rolling && !is_roll_anim(legs) {
            self.crouched_walk(set);
            cycle[2]
        } else {
            let backward = self.ps.flags & motion_flags::RUNNING_BACK != 0;
            let gait =
                self.saber_gait(walk_held, backward)
                    .unwrap_or(match (walk_held, backward) {
                        (false, false) => Anim::BOTH_RUN1,
                        (false, true) => Anim::BOTH_RUNBACK1,
                        (true, false) => Anim::BOTH_WALK1,
                        (true, true) => Anim::BOTH_WALKBACK1,
                    });
            let chosen = self.slope_return(gait);
            if self.ps.legs.anim != gait && chosen == gait {
                self.animator.play(self.ps, Parts::LOWER, gait, set);
            } else {
                self.animator.legs_next(self.ps, chosen);
            }
            if walk_held { cycle[0] } else { cycle[1] }
        };
        self.advance_footsteps(pace);
    }

    /// A crouched body running fast enough (or rolling out of the
    /// double-bladed kata) rolls the keys' way when there is room; true
    /// when a roll started.
    fn roll_from_crouch(&mut self, legs: Anim, velocity: Vec3) -> bool {
        let [kata_from, kata_to] = self.rules.weapons_in_hand.moves.soulcal_roll;
        let timer = self.ps.legs.timer;
        let fast = anim::is_run(legs)
            && dot(velocity, velocity) >= self.rules.movement.rolls.from_speed_squared;
        let kata = legs == Anim::BOTH_A7_SOULCAL && timer > kata_from && timer < kata_to;
        if roll_playing(self.ps, legs) || !(fast || kata) {
            return false;
        }
        let Some(roll) = self.keyed_roll() else {
            return false;
        };
        self.start_roll(roll);
        self.ps.events |= events::ROLL;
        self.maxs[2] = self.rules.movement.body.crouch_height;
        self.ps.eye_height = self.rules.movement.body.eye_height;
        self.ps.flags &= !motion_flags::DUCKED;
        self.ps.flags |= motion_flags::ROLLING;
        true
    }

    /// Plays `anim` on the legs, or carries on with it when it plays.
    fn crouch_in(&mut self, anim: Anim, set: u8) {
        if self.ps.legs.anim == anim {
            self.animator.legs_next(self.ps, anim);
        } else {
            self.animator.play(self.ps, Parts::LOWER, anim, set);
        }
    }

    fn crouched_walk(&mut self, set: u8) {
        let anim = if self.ps.flags & motion_flags::RUNNING_BACK != 0 {
            Anim::BOTH_CROUCH1WALKBACK
        } else {
            Anim::BOTH_CROUCH1WALK
        };
        self.crouch_in(anim, set);
    }

    // --- Slope stances ----------------------------------------------------

    /// The slope stance's family (0 left foot up, 1 right, 2 and 3 the same
    /// for the first saber style) and level (1 to 5) of `anim`, if it is one.
    fn slope_level(anim: Anim) -> Option<(u16, u16)> {
        if !anim.between(Anim::LEGS_LEFTUP1, Anim::LEGS_S1_RUP5) {
            return None;
        }
        let place = anim.index() - Anim::LEGS_LEFTUP1.index();
        Some((place / 5, place % 5 + 1))
    }

    /// The stance of `family` at `level`.
    fn slope_anim(family: u16, level: u16) -> Anim {
        Anim::LEGS_LEFTUP1.offset(i32::from(family * 5 + level - 1))
    }

    /// Leaving a slope stance a level at a time: while the legs stand high
    /// on a slope, the body holds still and steps down toward `wanted`.
    fn slope_return(&mut self, wanted: Anim) -> Anim {
        let legs = self.ps.legs.anim;
        match Self::slope_level(legs) {
            Some((_, level)) if level >= 2 => {
                let next = if self.ps.slope_next_ms < self.time_ms {
                    self.ps.slope_next_ms =
                        self.time_ms + self.rules.movement.footsteps.slope_back_ms;
                    legs.offset(-1)
                } else {
                    legs
                };
                self.ps.velocity = [0.0; 3];
                next
            }
            _ => wanted,
        }
    }

    /// Standing still on uneven ground, one foot higher than the other: the
    /// legs take the stance for the difference; true when they do.
    fn slope_stance(&mut self) -> bool {
        let slope_step = self.rules.movement.footsteps.slope_step;
        let slope_ms = self.rules.movement.footsteps.slope_ms;

        let legs = self.ps.legs.anim;
        let Some(feet) = self.animator.table.get(legs).feet else {
            return false;
        };
        let (sin, cos) = math::sin_cos_deg(self.ps.view[1]);
        let o = self.ps.origin;
        let bottom = o[2] + self.mins[2] + 1.0;
        let sole_height = |[x, y]: [f32; 2]| {
            let at = [o[0] + x * cos - y * sin, o[1] + x * sin + y * cos];
            let from = [at[0], at[1], bottom];
            let to = [at[0], at[1], bottom - slope_step * 10.0];
            self.trace(from, to, [-3.0, -3.0, 0.0], [3.0, 3.0, 1.0]).end[2]
        };
        let diff = sole_height(feet[0]) - sole_height(feet[1]);

        let level_up = (1..=5u16)
            .rev()
            .find(|&n| diff >= slope_step * f32::from(n));
        let (mut family, level) = match level_up {
            Some(n) => (0, n),
            None => match (1..=5u16)
                .rev()
                .find(|&n| diff <= slope_step * -f32::from(n))
            {
                Some(n) => (1, n),
                None => return false,
            },
        };
        let legs_stance = Self::slope_level(legs);
        if legs == Anim::BOTH_STAND1 || matches!(legs_stance, Some((2 | 3, _))) {
            family += 2;
        } else if !(matches!(legs, Anim::BOTH_STAND2 | Anim::BOTH_CROUCH1IDLE)
            || matches!(legs_stance, Some((0 | 1, _))))
        {
            return false;
        }
        let mut target = Self::slope_anim(family, level);

        if legs_stance.is_some() {
            if target != legs && self.ps.slope_next_ms < self.time_ms {
                target = legs.offset(if target > legs { 1 } else { -1 });
                self.ps.slope_next_ms = self.time_ms + slope_ms;
            }
        } else {
            let side = family % 2;
            let family = if legs == Anim::BOTH_STAND1 {
                side + 2
            } else {
                side
            };
            target = Self::slope_anim(family, 1);
            self.ps.slope_next_ms = self.time_ms + slope_ms;
        }
        self.animator.legs_next(self.ps, target);
        true
    }

    /// The torso takes the legs' animation once nothing holds it (a plain
    /// stand for a slope stance).
    pub(super) fn torso_follows_legs(&mut self) {
        if self.ps.torso.timer > 0 {
            return;
        }
        let legs = self.ps.legs.anim;
        if anim::is_slope_stance(legs) {
            self.animator.play(
                self.ps,
                Parts::UPPER,
                Anim::BOTH_STAND1,
                play_flags::OVER_ANY,
            );
        } else if self.ps.torso.anim != legs {
            self.animator
                .play(self.ps, Parts::UPPER, legs, play_flags::OVER_ANY);
        }
    }

    fn saber(&self) -> Option<&crate::combat::saber::SaberState> {
        self.arms.as_deref().map(|arms| &arms.fighter.saber)
    }

    fn lit(&self) -> Option<(&crate::combat::saber::SaberState, bool)> {
        let arms = self.arms.as_deref()?;
        let hand = arms.fighter.hand;
        let saber = &arms.fighter.saber;
        (arms.kit.blade(hand).is_some() && saber.on).then(|| {
            (
                saber,
                arms.kit.forced_style(hand) == Some(crate::combat::saber::Style::Dual),
            )
        })
    }

    pub(super) fn floored(&self) -> bool {
        self.saber()
            .is_some_and(crate::combat::saber::SaberState::floored)
    }

    pub(super) fn floor_anim_held(&self) -> bool {
        is_knockdown(self.ps.legs.anim) && self.ps.legs.timer != 0
    }

    pub(super) fn saber_stand(&self) -> Option<Anim> {
        self.lit()
            .map(|(saber, pair)| sim_world::motion::blade_stance(saber, pair))
    }

    pub(super) fn saber_gait(&self, walking: bool, backward: bool) -> Option<Anim> {
        use crate::combat::saber::Style;
        let (saber, _) = self.lit()?;
        let style = saber.style?;
        if backward && !walking {
            return Some(Anim::BOTH_RUNBACK2);
        }
        let (run, walk, walk_back) = match style {
            Style::Staff => (
                Anim::BOTH_RUN_STAFF,
                Anim::BOTH_WALK_STAFF,
                Anim::BOTH_WALKBACK_STAFF,
            ),
            Style::Dual => (
                Anim::BOTH_RUN_DUAL,
                Anim::BOTH_WALK_DUAL,
                Anim::BOTH_WALKBACK_DUAL,
            ),
            Style::Fast | Style::Medium | Style::Strong | Style::Desann | Style::Tavion => {
                (Anim::BOTH_RUN2, Anim::BOTH_WALK2, Anim::BOTH_WALKBACK2)
            }
        };
        Some(match (walking, backward) {
            (false, _) => run,
            (true, false) => walk,
            (true, true) => walk_back,
        })
    }

    pub(super) fn spinning_attack(&self) -> bool {
        self.saber()
            .is_some_and(|saber| saber.current_move == crate::combat::saber::Move::SPINATTACK)
    }

    /// Takes the keys of a character that a move of a mod holds, and says whether its view stays
    /// as it is. It gives `None` when no move holds the character. This is no part of a combat
    /// stage, because a move holds its characters in a game without those stages too.
    fn held_keys(&mut self) -> Option<bool> {
        let lock = self.arms.as_ref()?.fighter.lock?;
        self.cmd.buttons = 0;
        self.cmd.holds = 0;
        if lock.keeps_still() {
            self.cmd.forward = 0;
            self.cmd.right = 0;
            self.cmd.up = 0;
        }
        Some(lock.keeps_view())
    }

    fn weapon_keys(&mut self) -> bool {
        if let Some(keeps_view) = self.held_keys() {
            return keeps_view;
        }
        let Some(arms) = self.arms.take() else {
            return false;
        };
        let hold = if let Some(action) = arms.action {
            let mut ctx = sim_world::motion::MotionStepCtx {
                ps: self.ps,
                cmd: &mut self.cmd,
                raw: self.raw,
                angles_before: self.angles_before,
                animator: self.animator,
                collision: self.collision,
                rules: self.rules,
                time_ms: self.time_ms,
                ms: self.ms,
                seconds: self.seconds,
                mins: self.mins,
                maxs: self.maxs,
            };
            action.weapon_keys(&mut ctx, arms)
        } else {
            false
        };
        self.arms = Some(arms);
        hold
    }

    fn special_move_keys(&mut self) -> bool {
        // A move of a mod ends what the character did before.
        let is_held = |arms: &&mut Arms<'_>| arms.fighter.lock.is_some();
        if self.arms.as_ref().is_some_and(is_held) {
            return false;
        }
        let Some(arms) = self.arms.take() else {
            return false;
        };
        let hold = if let Some(action) = arms.action {
            let mut ctx = sim_world::motion::MotionStepCtx {
                ps: self.ps,
                cmd: &mut self.cmd,
                raw: self.raw,
                angles_before: self.angles_before,
                animator: self.animator,
                collision: self.collision,
                rules: self.rules,
                time_ms: self.time_ms,
                ms: self.ms,
                seconds: self.seconds,
                mins: self.mins,
                maxs: self.maxs,
            };
            action.special_move_keys(&mut ctx, arms)
        } else {
            false
        };
        self.arms = Some(arms);
        hold
    }

    fn saber_speed(&mut self, speed: f32) -> f32 {
        let Some(arms) = self.arms.take() else {
            return speed;
        };
        let next = if let Some(action) = arms.action {
            let ctx = sim_world::motion::MotionStepCtx {
                ps: self.ps,
                cmd: &mut self.cmd,
                raw: self.raw,
                angles_before: self.angles_before,
                animator: self.animator,
                collision: self.collision,
                rules: self.rules,
                time_ms: self.time_ms,
                ms: self.ms,
                seconds: self.seconds,
                mins: self.mins,
                maxs: self.maxs,
            };
            action.saber_speed(&ctx, arms, speed)
        } else {
            speed
        };
        self.arms = Some(arms);
        next
    }

    fn weapon_step(&mut self) {
        let Some(arms) = self.arms.take() else {
            self.torso_follows_legs();
            return;
        };
        let mut ctx = sim_world::motion::MotionStepCtx {
            ps: self.ps,
            cmd: &mut self.cmd,
            raw: self.raw,
            angles_before: self.angles_before,
            animator: self.animator,
            collision: self.collision,
            rules: self.rules,
            time_ms: self.time_ms,
            ms: self.ms,
            seconds: self.seconds,
            mins: self.mins,
            maxs: self.maxs,
        };
        let hands_busy = ctx.weapon_housekeeping_pre(arms);
        if let Some(action) = arms.action {
            action.weapon_step(&mut ctx, arms, hands_busy);
        } else {
            ctx.weapon_housekeeping_fallback(arms, hands_busy);
        }
        self.arms = Some(arms);
    }
}
