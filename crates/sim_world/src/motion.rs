//! Character movement state, flags, animation table, and the [`Player`] ECS component.

pub mod anim;

use bevy_ecs::prelude::*;

use crate::math::{self, Vec3};

pub use anim::{
    Anim, AnimInfo, AnimTable, Animator, Part, Parts, clip_speed, clip_speed_with_rules,
    in_special_jump, is_cartwheel, is_flip, is_grapple, is_jump, is_kata, is_kick, is_knockdown,
    is_landing, is_leap, is_lit_stance, is_roll, is_run, is_saber_swing_anim, is_slope_stance,
    is_special_move, is_spin, play_flags, roll_playing, roll_spent, single_transition, standing,
};

pub use collision::UNIT;
pub use collision::player::{
    BASE_SPEED, GRAVITY, HALF_WIDTH, SOLE_Z, STAND_HEIGHT, STEP_HEIGHT, WALKABLE_NORMAL_Z,
};

/// A jump's upward speed as it leaves the ground (units/s).
pub const JUMP_SPEED: f32 = rules::movement::air::JUMP_SPEED;
/// The box's top above the origin while crouched or rolling.
pub const CROUCH_HEIGHT: f32 = rules::movement::body::CROUCH_HEIGHT;
/// The eyes above the origin, standing or rolling, and crouched.
pub const EYE_HEIGHT: f32 = rules::movement::body::EYE_HEIGHT;
pub const CROUCH_EYE_HEIGHT: f32 = rules::movement::body::CROUCH_EYE_HEIGHT;
/// The share of its speed ground friction takes from a body each second.
pub const FRICTION: f32 = rules::movement::ground::FRICTION;

/// The movement state's flag bits.
pub mod motion_flags {
    pub const DUCKED: u16 = 1;
    pub const JUMP_PRESSED: u16 = 2;
    pub const ROLLING: u16 = 4;
    pub const JUMPED_BACK: u16 = 8;
    pub const RUNNING_BACK: u16 = 16;
    /// `hold_ms` holds a landing: the velocity is kept through it.
    pub const LAND_HOLD: u16 = 32;
    /// Dead: no input, the view held, a corpse's friction on the ground,
    /// the death animation left alone.
    pub const DEAD: u16 = 64;
    /// `hold_ms` holds a hit's knockback: no ground friction, air control
    /// on the ground.
    pub const KNOCKBACK_HOLD: u16 = 128;
    /// Ours, not JA's: use held since it acted on something (used, talked
    /// to, refused by a lock: `world::interact`); it is not tried again
    /// until use is released, as KOTOR's click uses once.
    pub const USE_SPENT: u16 = 256;
    /// Ours: KOTOR's walker moved the body this step (`carry`), not the
    /// move's own physics; the next step that does not walk starts it still.
    pub const CARRIED: u16 = 512;
    /// Ours: the body moves at KOTOR's pace this step (`walk::paced`): it
    /// walks or runs as its move says whatever its keys, and gathers speed
    /// as at JA's stop speed at least, so a walk slower than that gets
    /// going (JA's ground friction holds back any slower wish, KOTOR's
    /// movers have none).
    pub const PACED: u16 = 1024;
}

/// What a step did, for sounds and effects.
pub mod events {
    pub const JUMP: u8 = 1;
    /// Landed hard enough to hurt.
    pub const FALL: u8 = 2;
    /// Landed softly (a footstep's sound).
    pub const LAND: u8 = 4;
    pub const ROLL: u8 = 8;
    /// Walked up a step.
    pub const STEP: u8 = 16;
    /// A saber swing started.
    pub const SABER_ATTACK: u8 = 32;
    /// The saber lit.
    pub const SABER_ON: u8 = 64;
    /// A special wanted more Force than the pool holds.
    pub const NO_POWER: u8 = 128;
}

/// What the player stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    /// The level.
    World,
    /// An entity (a door, a placeable, a body).
    Entity(u32),
}

/// How long a body has kept running into another character, and the
/// characters it walks through until the two have parted
/// (`world::jams`). Entities are the bodies' (`world::BODY` set); 0 is
/// none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Jam {
    /// The character it ran into on its last step.
    pub by: u32,
    /// For how long it has run into that one without a break (sim
    /// milliseconds).
    pub ms: u32,
    /// The characters it walks through, the older first.
    pub passing: [u32; 2],
}

/// A player's movement state, in JA units: the snapshot carries it whole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionState {
    /// The box's origin, 24 units above its soles.
    pub origin: Vec3,
    /// Units per second.
    pub velocity: Vec3,
    /// Where the player looks (pitch, yaw, roll; degrees).
    pub view: Vec3,
    /// Added to the command's angles: the view the sim sets survives the
    /// next command.
    pub view_offset: [i16; 3],
    pub ground: Option<Ground>,
    /// `motion_flags`.
    pub flags: u16,
    /// Milliseconds a landing or a knockback still holds.
    pub hold_ms: i32,
    pub legs: Part,
    pub torso: Part,
    /// Which way the keys push: 0 forward, counting 45° steps to the left.
    pub push_dir: u8,
    /// Went far enough off the ground to land with an animation.
    pub in_air_anim: bool,
    /// The footstep cycle (0 to 255).
    pub footstep_cycle: u8,
    /// The box's top above the origin (40 standing, 16 crouched).
    pub maxs_z: f32,
    pub eye_height: f32,
    /// The height the last jump left the ground at; 0.0 for none.
    pub takeoff_z: f32,
    /// When the slope stance may step next (sim milliseconds).
    pub slope_next_ms: u64,
    /// The run speed this body moves at, and the gravity it falls by.
    pub run_speed: f32,
    pub gravity: f32,
    /// What the last step did (`events`).
    pub events: u8,
    /// The last command's angles: a step without a command keeps them.
    pub command_angles: [i16; 3],
    /// The last command's crosshair line (`Command::aim`), kept likewise.
    pub command_aim: [i8; 3],
    /// Sim time before which holding use does nothing (JA tries a use at
    /// intervals while it is held).
    pub next_use_ms: u64,
    /// The character it keeps running into, and those it walks through.
    pub jam: Jam,
}

impl MotionState {
    /// A body at rest at `origin`, facing `yaw` degrees, standing upright.
    #[inline]
    pub fn standing(origin: Vec3, yaw: f32) -> MotionState {
        MotionState {
            origin,
            velocity: [0.0; 3],
            view: [0.0, yaw, 0.0],
            view_offset: [0; 3],
            ground: None,
            flags: 0,
            hold_ms: 0,
            legs: Part::default(),
            torso: Part::default(),
            push_dir: 0,
            in_air_anim: false,
            footstep_cycle: 0,
            maxs_z: STAND_HEIGHT,
            eye_height: EYE_HEIGHT,
            takeoff_z: 0.0,
            slope_next_ms: 0,
            run_speed: BASE_SPEED,
            gravity: GRAVITY,
            events: 0,
            command_angles: [0, math::degrees_to_short(yaw), 0],
            command_aim: [0; 3],
            next_use_ms: 0,
            jam: Jam::default(),
        }
    }

    /// A body lying dead at `origin`, facing `yaw` degrees. Its legs and
    /// torso hold the first death animation. The view draws a body that is
    /// dead when it is first seen at the animation's end, lying down.
    #[inline]
    pub fn dead(origin: Vec3, yaw: f32) -> MotionState {
        let mut motion = MotionState::standing(origin, yaw);
        motion.flags |= motion_flags::DEAD;
        motion.legs.anim = Anim::BOTH_DEATH1;
        motion.torso.anim = Anim::BOTH_DEATH1;
        motion
    }

    /// Turns the view to `view` (degrees), whatever the commands' angles:
    /// the deltas take up the difference, so the next command keeps it.
    #[inline]
    pub fn set_view(&mut self, view: Vec3) {
        for (axis, delta) in self.view_offset.iter_mut().enumerate() {
            *delta = math::degrees_to_short(view[axis]).wrapping_sub(self.command_angles[axis]);
        }
        self.view = view;
    }

    /// Turns to face `yaw` degrees (as a short angle reads it), keeping the
    /// pitch and roll.
    #[inline]
    pub fn face(&mut self, yaw: f32) {
        let yaw = math::short_to_degrees(math::degrees_to_short(yaw));
        self.set_view([self.view[0], yaw, self.view[2]]);
    }

    #[inline]
    pub fn ducked(&self) -> bool {
        self.flags & motion_flags::DUCKED != 0
    }
}

/// A moving character's kinematics component.
#[derive(Component)]
pub struct Player(pub MotionState);

/// Plays `anim` as a reaction on the torso only or on both parts.
#[inline]
pub fn react(ps: &mut MotionState, anims: &AnimTable, anim: Anim, torso_only: bool) {
    let animator = Animator {
        table: anims,
        sent_legs: ps.legs.anim,
        sent_torso: ps.torso.anim,
    };
    let parts = if torso_only {
        Parts::UPPER
    } else {
        Parts::WHOLE
    };
    animator.play(
        ps,
        parts,
        anim,
        play_flags::OVER_ANY | play_flags::HOLD_FULL,
    );
}

/// Starts `anim` on the torso for a weapon shot unless the character is dead
/// or the animation clip is missing.
#[inline]
pub fn begin_torso(ps: &mut MotionState, anims: &AnimTable, anim: Anim, sent: Anim) {
    if ps.flags & motion_flags::DEAD == 0 && !anims.get(anim).missing() {
        ps.begin_torso(anim, sent);
    }
}

/// Torso firing animation for a one-handed pistol or a two-handed rifle.
#[inline]
pub fn gun_shot(one_handed: bool) -> Anim {
    if one_handed {
        Anim::BOTH_ATTACK2
    } else {
        Anim::BOTH_ATTACK3
    }
}
