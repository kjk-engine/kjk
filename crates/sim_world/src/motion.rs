//! Character movement state, flags, animation table, and the [`Player`] ECS component.

pub mod anim;

use bevy_ecs::prelude::*;
use collision::{CollisionWorld, Contents, Extents, Shape};
use sim_core::SimId;
use sim_core::hooks::MotionOut;
use sim_core::rng::SimRng;

use crate::combat::fighter::{Fighter, Sheath, keep_out};
use crate::hooks::MoveSite;
use crate::input::{Command, buttons, holds};
use crate::math::{self, Vec3, scale};
use crate::saber::{
    Block, Blocked, Change, Duel, Getup, Hand, Held, Kit, Move as SaberMove, SaberRules,
    SaberState, Style, TransitionPace,
};

pub use anim::{
    Anim, AnimDigests, AnimInfo, AnimTable, Animator, Part, Parts, clip_speed,
    clip_speed_with_rules, in_special_jump, is_cartwheel, is_flip, is_grapple, is_jump, is_kata,
    is_kick, is_knockdown, is_landing, is_leap, is_lit_stance, is_roll, is_run,
    is_saber_swing_anim, is_slope_stance, is_special_move, is_spin, play_flags, roll_playing,
    roll_spent, single_transition, standing,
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
    /// Ours: a script's push slides the body back at `velocity` under
    /// Classic movement, for as long as `hold_ms` says. A push that has just
    /// begun has no time left yet, because the movement stage first finds
    /// out how far the way is clear (`world::slide`).
    pub const PUSHED: u16 = 2048;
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

    /// Notes the height a jump leaves from. It never becomes exactly 0.0,
    /// which stands for no jump.
    #[inline]
    pub fn take_off_at(&mut self, z: f32) {
        self.takeoff_z = if z == 0.0 { z - 0.1 } else { z };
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

    /// The angles that the last command looks along (pitch, yaw and roll, in
    /// degrees). This is `view` in Jedi Academy's movement. In `ground_nav` the
    /// body turns apart from it.
    #[inline]
    pub fn heading(&self) -> Vec3 {
        std::array::from_fn(|axis| {
            math::short_to_degrees(self.command_angles[axis].wrapping_add(self.view_offset[axis]))
        })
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

/// Another character as seen by a saber move's trace checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Other {
    pub entity: u32,
    pub legs: Anim,
}

/// Result of a box trace during a motion step.
#[derive(Debug, Clone, Copy)]
pub struct MotionHit {
    pub fraction: f32,
    pub end: Vec3,
    pub normal: Vec3,
    pub all_solid: bool,
    pub ground: Ground,
    pub contents: Contents,
}

/// Borrowed weapon-step inputs passed into `move_body` and `carry`.
pub struct Arms<'a> {
    pub fighter: &'a mut Fighter,
    pub kit: &'a Kit,
    /// True for a player's body or a leader under duel rules.
    pub player: bool,
    /// True when a seat's keys act through this body.
    pub keyed: bool,
    /// Sorted by entity number.
    pub others: &'a [Other],
    /// Returns true when `entity` from `others` is hostile to this actor.
    pub is_hostile: &'a dyn Fn(u32) -> bool,
    pub rng: &'a mut SimRng,
    /// Current enemy's eye position in JA units, when one is targeted.
    pub enemy: Option<Vec3>,
    /// True when a party member is in a scene and not fighting.
    pub at_rest: bool,
    /// True when the player's draw/holster key drew the weapon this step.
    pub drew: bool,
    /// Active saber rules for this body.
    pub rules: SaberRules,
    /// True when targeted blocks apply to this body.
    pub targeted: bool,
    /// Actor's entity ID seen by lightsaber move hooks.
    pub id: SimId,
    /// Move hook and mod-style evaluator.
    pub moves: MoveSite<'a>,
    /// Optional per-tick motion override produced by `kjk_move_tick` hooks.
    pub motion_out: Option<MotionOut>,
    /// Real-time weapon and saber motion driver from [`crate::stages::SimPlugin`].
    pub action: Option<&'a dyn ActionMotion>,
}

/// Borrowed per-step motion state passed from `sim::motion::Move` into [`ActionMotion`].
pub struct MotionStepCtx<'a> {
    pub ps: &'a mut MotionState,
    pub cmd: &'a mut Command,
    pub raw: Command,
    pub angles_before: [i16; 3],
    pub animator: Animator<'a>,
    pub collision: &'a dyn CollisionWorld,
    pub rules: &'a ::rules::RuleBook,
    pub time_ms: u64,
    pub ms: i32,
    pub seconds: f32,
    pub mins: Vec3,
    pub maxs: Vec3,
}

impl MotionStepCtx<'_> {
    /// Sweeps a box or upright body against `collision` with `mask`.
    #[inline]
    pub fn trace_masked(
        &self,
        start: Vec3,
        end: Vec3,
        mins: Vec3,
        maxs: Vec3,
        mask: Contents,
    ) -> MotionHit {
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
        MotionHit {
            fraction: trace.fraction,
            end,
            normal: trace.plane.normal,
            all_solid: trace.all_solid,
            ground: trace.entity.map_or(Ground::World, Ground::Entity),
            contents: trace.contents,
        }
    }

    /// Sweeps a box or upright body against player-solid geometry.
    #[inline]
    pub fn trace(&self, start: Vec3, end: Vec3, mins: Vec3, maxs: Vec3) -> MotionHit {
        self.trace_masked(start, end, mins, maxs, Contents::PLAYER_SOLID)
    }

    /// Records the jump takeoff height without ever storing exact zero.
    #[inline]
    pub fn set_jump_start(&mut self, z: f32) {
        self.ps.take_off_at(z);
    }

    /// Sets the torso animation from the legs once the torso timer expires.
    #[inline]
    pub fn torso_follows_legs(&mut self) {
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

    /// Returns true when the legs are locked in a knockdown or getup clip.
    #[inline]
    pub fn floor_anim_held(&self) -> bool {
        anim::is_knockdown(self.ps.legs.anim) && self.ps.legs.timer != 0
    }

    /// Zeroes all directional movement axes on the working command.
    #[inline]
    pub fn still(&mut self) {
        self.cmd.forward = 0;
        self.cmd.right = 0;
        self.cmd.up = 0;
    }

    /// Launches the body upward at `speed` units per second.
    #[inline]
    pub fn hop(&mut self, speed: f32) {
        self.ps.velocity[2] = speed;
        self.set_jump_start(self.ps.origin[2]);
        self.ps.events |= events::JUMP;
    }

    /// Runs weapon housekeeping shared by all combat modes before mode-specific
    /// weapon steps.
    ///
    /// Resets an emptied off hand to hand 0, turns off a lightsaber while held
    /// in a Force Grip, clears `block_held`, and advances knockdown hand recovery.
    /// Returns true when the hands are busy with a Force power or knockdown.
    #[inline]
    pub fn weapon_housekeeping_pre(&mut self, arms: &mut Arms<'_>) -> bool {
        if arms.fighter.hand == 1 && arms.kit.held(1) == Held::Nothing {
            arms.fighter.hand = 0;
        }
        let hand = arms.fighter.hand;
        if arms.fighter.force.gripped_by.is_some()
            && arms.kit.blade(hand).is_some_and(|blade| blade.saber)
        {
            arms.fighter.saber.on = false;
        }
        arms.fighter.saber.duel.block_held = false;
        arms.fighter.force.hand_out(self.time_ms) || self.hand_state(arms)
    }

    /// Lowers a blaster (`TORSO_DROPWEAP1`) and keeps `weapon_wait_ms` at least
    /// as long as the drop duration.
    #[inline]
    fn lower_gun(&mut self, arms: &mut Arms<'_>) {
        self.animator.play(
            self.ps,
            Parts::UPPER,
            Anim::TORSO_DROPWEAP1,
            play_flags::OVER_ANY | play_flags::HOLD_FULL,
        );
        let drop = self.rules.weapons_in_hand.change.drop_ms;
        arms.fighter.weapon_wait_ms = arms.fighter.weapon_wait_ms.max(drop);
    }

    /// Runs the shared weapon draw, `keep_out`, gun auto-lower, holster
    /// completion, and leap/roll weapon-wait steps used by both real-time and
    /// Classic-only builds.
    #[inline]
    pub fn weapon_draw_and_sheath(&mut self, arms: &mut Arms<'_>, power_throw: bool) {
        let now = self.time_ms;
        let hand = arms.fighter.hand;
        let gun = matches!(arms.kit.held(hand), Held::Blaster(_));

        let feat = gun && self.cmd.holds & holds::FEAT != 0;
        let attack = feat
            || self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
            || self.cmd.holds & holds::GRAB != 0
            || power_throw;
        if gun && (arms.drew || (attack && arms.fighter.weapon_away(now))) {
            self.animator.play(
                self.ps,
                Parts::UPPER,
                Anim::TORSO_RAISEWEAP1,
                play_flags::OVER_ANY,
            );
            crate::combat::weapons::pair_raise(
                arms.fighter,
                self.rules.weapons_in_hand.change.raise_ms,
            );
            arms.fighter.shooting.lower();
        }
        if attack {
            keep_out(arms.fighter, now);
        }

        let until = arms.fighter.combat_until.max(arms.fighter.saber.out_until);
        let lapsed = until > 0 && until <= now && until + self.ms as u64 > now;
        if gun && arms.fighter.sheath == Sheath::Fight && arms.fighter.target.is_none() && lapsed {
            self.lower_gun(arms);
        }

        let lit_blade = arms.kit.blade(hand).is_some() && arms.fighter.saber.on;
        if arms.fighter.sheath == Sheath::Holstering && !lit_blade {
            if gun {
                self.lower_gun(arms);
            }
            arms.fighter.sheath = Sheath::Holstered;
        }

        let legs = self.ps.legs.anim;
        if is_leap(legs) || roll_playing(self.ps, legs) || roll_spent(self.ps, legs) {
            arms.fighter.weapon_wait_ms = arms.fighter.weapon_wait_ms.max(self.ps.legs.timer);
        }
    }

    /// Returns true when the command asks to throw a lightsaber via the Force
    /// power button (`throw::is_throw`) and the fighter can pay for and launch
    /// it right now (ignoring weapon timer and ahead room, which the action
    /// layer checks).
    #[inline]
    pub fn can_power_throw(&self, arms: &Arms<'_>) -> bool {
        let Some(known) = arms.kit.throw else {
            return false;
        };
        let fighter = &*arms.fighter;
        self.cmd.buttons & buttons::FORCE_POWER != 0
            && crate::saber::throw::is_throw(self.cmd.force)
            && self.cmd.force == known.row
            && fighter.saber.thrown.is_none()
            && fighter.force.gripped_by.is_none()
            && !fighter.force.stunned(self.time_ms)
            && fighter.fp >= known.cost
    }

    /// Returns true when a lightsaber in hand is kept unlit because of Stealth Mode.
    #[inline]
    pub fn blade_dark(&self, arms: &Arms<'_>, power_throw: bool) -> bool {
        arms.fighter.covert.stealth
            && self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) == 0
            && !power_throw
            && matches!(
                arms.fighter.saber.current_move,
                SaberMove::READY | SaberMove::NONE | SaberMove::DRAW | SaberMove::PUTAWAY
            )
    }

    /// Returns true when a blade in hand is in low ready (`holds::LOWERED`).
    #[inline]
    fn blade_lowered(&self, arms: &Arms<'_>, power_throw: bool) -> bool {
        self.cmd.holds & holds::LOWERED != 0
            && self.cmd.holds & holds::BLOCK == 0
            && self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) == 0
            && !power_throw
            && matches!(
                arms.fighter.saber.current_move,
                SaberMove::READY | SaberMove::NONE | SaberMove::DRAW | SaberMove::PUTAWAY
            )
    }

    /// Returns true when a lit blade in hand turns off for Stealth Mode or low ready.
    #[inline]
    pub fn blade_goes_dark(&self, arms: &Arms<'_>, saber: bool, power_throw: bool) -> bool {
        let state = &arms.fighter.saber;
        state.on
            && matches!(arms.fighter.sheath, Sheath::Fight | Sheath::Drawn)
            && state.change == Change::None
            && state.thrown.is_none()
            && ((saber && self.blade_dark(arms, power_throw))
                || self.blade_lowered(arms, power_throw))
    }

    /// Returns true when a lit blade in hand goes away because combat ended, the
    /// character entered a conversation (`at_rest`), or the player holstered it.
    #[inline]
    pub fn blade_sheathes(&self, arms: &Arms<'_>, power_throw: bool) -> bool {
        let fighter = &*arms.fighter;
        let swinging = !matches!(
            fighter.saber.current_move,
            SaberMove::READY | SaberMove::NONE
        ) || self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
            || power_throw;
        fighter.saber.on
            && fighter.saber.change == Change::None
            && fighter.saber.thrown.is_none()
            && !swinging
            && (arms.at_rest || fighter.weapon_away(self.time_ms))
    }

    /// Returns true when an unlit blade in hand lights without an attack (player
    /// draw, combat start, or TSL fake combat).
    #[inline]
    pub fn blade_draws(&self, arms: &Arms<'_>, saber: bool, power_throw: bool) -> bool {
        let fighter = &*arms.fighter;
        let wanted = match fighter.sheath {
            Sheath::Fight => saber && (fighter.target.is_some() || fighter.in_combat(self.time_ms)),
            Sheath::Drawn => true,
            Sheath::Holstered | Sheath::Holstering | Sheath::Lit => false,
        };
        !arms.at_rest
            && !(saber && self.blade_dark(arms, power_throw))
            && !self.blade_lowered(arms, power_throw)
            && !fighter.saber.on
            && wanted
            && fighter.saber.change == Change::None
            && fighter.saber.thrown.is_none()
            && fighter.force.gripped_by.is_none()
    }

    /// Clears blade state when no blade is held in the active hand (for example
    /// after unequipping or swapping to a blaster).
    #[inline]
    pub fn clear_unheld_blade(&self, arms: &mut Arms<'_>) {
        let saber = &mut arms.fighter.saber;
        if saber.on || !matches!(saber.current_move, SaberMove::READY | SaberMove::NONE) {
            saber.on = false;
            saber.current_move = SaberMove::NONE;
            saber.blocking = Block::No;
            saber.chain = 0;
        }
    }

    /// Lights the lightsaber blade and emits `events::SABER_ON`.
    #[inline]
    pub fn ignite_blade(&mut self, arms: &mut Arms<'_>) {
        arms.fighter.saber.on = true;
        self.ps.events |= events::SABER_ON;
    }

    /// Runs shared weapon housekeeping when no [`ActionMotion`] plugin is active.
    ///
    /// Runs weapon draw/sheath (`keep_out`, gun raise/lower, holster), shared
    /// lightsaber on/off rules (combat, conversations, Stealth Mode, unequip or
    /// swap, draw, and TSL fake combat), timer countdowns, and torso alignment.
    pub fn weapon_housekeeping_fallback(&mut self, arms: &mut Arms<'_>, hands_busy: bool) {
        if hands_busy {
            return;
        }
        self.weapon_draw_and_sheath(arms, false);
        let hand = arms.fighter.hand;
        if let Some(blade) = arms.kit.blade(hand) {
            if self.blade_goes_dark(arms, blade.saber, false) {
                arms.fighter.saber.on = false;
                if arms.keyed {
                    arms.fighter.sheath = Sheath::Drawn;
                }
            }
            if self.blade_sheathes(arms, false) {
                if arms.fighter.sheath == Sheath::Holstering {
                    arms.fighter.sheath = Sheath::Holstered;
                }
                arms.fighter.saber.on = false;
            }
            if self.blade_draws(arms, blade.saber, false) {
                self.ignite_blade(arms);
            }
        } else {
            self.clear_unheld_blade(arms);
        }
        if arms.fighter.weapon_wait_ms > 0 {
            arms.fighter.weapon_wait_ms -= self.ms;
        }
        if arms.fighter.shooting.off_ms > 0 {
            arms.fighter.shooting.off_ms = (arms.fighter.shooting.off_ms - self.ms).max(0);
        }
        if arms.fighter.weapon_wait_ms <= 0 && arms.fighter.saber.change == Change::Raising {
            arms.fighter.saber.change = Change::None;
        }
        self.torso_follows_legs();
    }

    /// Advances knockdown recovery from `Hand::Knockdown` through `Hand::Risen`
    /// back to `Hand::None`, returning true while the character remains down.
    fn hand_state(&mut self, arms: &mut Arms<'_>) -> bool {
        let now = self.time_ms;
        let saber = &mut arms.fighter.saber;
        match saber.hand {
            Hand::Knockdown if saber.hand_until >= now => {
                saber.current_move = SaberMove::NONE;
                saber.blocking = Block::No;
                saber.blocked = Blocked::None;
                saber.change = Change::None;
                arms.fighter.weapon_wait_ms = 0;
            }
            Hand::Knockdown if saber.getup == Getup::Down => {
                self.get_up(arms);
                arms.fighter.saber.quicker = false;
            }
            Hand::Knockdown | Hand::Risen if saber.hand_until < now => {
                saber.hand = Hand::Risen;
            }
            _ => {}
        }

        let saber = &mut arms.fighter.saber;
        match saber.hand {
            Hand::None => false,
            Hand::Risen => {
                saber.change = Change::Raising;
                saber.hand = Hand::None;
                arms.fighter.weapon_wait_ms += self.rules.weapons_in_hand.change.raise_ms;
                false
            }
            Hand::Knockdown => {
                let thrown = matches!(
                    self.ps.legs.anim,
                    Anim::BOTH_KNOCKDOWN2 | Anim::BOTH_PLAYER_PA_3_FLY
                );
                let anim = match saber.getup {
                    Getup::Down if thrown => self.ps.legs.anim,
                    Getup::Down => Anim::BOTH_KNOCKDOWN1,
                    Getup::Plain => Anim::BOTH_GETUP1,
                    Getup::Force => Anim::BOTH_FORCE_GETUP_B1,
                    Getup::Quick => Anim::BOTH_FORCE_GETUP_B3,
                };
                let set = play_flags::OVER_ANY | play_flags::HOLD_FULL;
                self.animator.play(self.ps, Parts::UPPER, anim, set);
                self.ps.torso.timer = 1;
                self.animator.play(self.ps, Parts::LOWER, anim, set);
                self.ps.legs.timer = 1;
                true
            }
        }
    }

    /// Selects a getup animation once the knockdown duration has elapsed.
    fn get_up(&mut self, arms: &mut Arms<'_>) {
        let now = self.time_ms;
        let keys = self.raw;
        let weary = arms.rules.block_points() && arms.keyed && arms.fighter.saber.duel.tired();
        let knockdown = &self.rules.weapons_in_hand.knockdown;
        let saber = &mut arms.fighter.saber;
        let acrobatic = |saber: &mut SaberState, ps: &mut MotionState| {
            saber.getup = Getup::Quick;
            saber.hand_until = now + knockdown.force_getup_ms;
            ps.velocity[2] = knockdown.getup_lift;
        };
        if (keys.forward != 0) != (keys.right != 0) {
            let roll = match (keys.forward, keys.right) {
                (f, _) if f > 0 => Anim::BOTH_GETUP_BROLL_F,
                (f, _) if f < 0 => Anim::BOTH_GETUP_BROLL_B,
                (_, r) if r > 0 => Anim::BOTH_GETUP_BROLL_R,
                _ => Anim::BOTH_GETUP_BROLL_L,
            };
            self.animator.play(
                self.ps,
                Parts::WHOLE,
                roll,
                play_flags::OVER_ANY | play_flags::HOLD_FULL,
            );
            saber.hand = Hand::None;
        } else if !weary && keys.up != 0 && arms.kit.force_jump > 1 {
            acrobatic(saber, self.ps);
        } else if !weary && keys.up != 0 {
            saber.getup = Getup::Force;
            saber.hand_until = now + knockdown.force_getup_ms;
        } else if now - saber.hand_until > knockdown.lie_ms {
            if saber.quicker {
                acrobatic(saber, self.ps);
            } else {
                saber.getup = Getup::Plain;
                saber.hand_until = now + knockdown.plain_getup_ms;
            }
        }
    }
}

/// Real-time weapon and saber motion steps invoked from `sim::motion::Move`.
pub trait ActionMotion: Send + Sync {
    /// Adjusts command keys for active weapon and saber moves before movement.
    fn weapon_keys(&self, ctx: &mut MotionStepCtx<'_>, arms: &Arms<'_>) -> bool;

    /// Adjusts command keys for leaping or special saber moves before movement.
    fn special_move_keys(&self, ctx: &mut MotionStepCtx<'_>, arms: &Arms<'_>) -> bool;

    /// Scales movement speed while a weapon or saber attack is active.
    fn saber_speed(&self, ctx: &MotionStepCtx<'_>, arms: &Arms<'_>, speed: f32) -> f32;

    /// Runs the post-movement real-time weapon, saber, kick, grapple, and turn
    /// step after shared housekeeping has run.
    fn weapon_step(&self, ctx: &mut MotionStepCtx<'_>, arms: &mut Arms<'_>, hands_busy: bool);
}

/// Returns the torso ready pose for a one-handed or two-handed blaster.
#[inline]
pub fn gun_ready(one_handed: bool) -> Anim {
    if one_handed {
        Anim::TORSO_WEAPONREADY2
    } else {
        Anim::TORSO_WEAPONREADY3
    }
}

/// Plays `anim` as a reaction from outside the move (a death, a pain, a shot):
/// on the torso only, or on both parts, over what plays, held for its length.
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

/// Plays `anim` on both parts as a reaction, started over when it already
/// plays.
#[inline]
pub fn react_anew(ps: &mut MotionState, anims: &AnimTable, anim: Anim) {
    let animator = Animator {
        table: anims,
        sent_legs: ps.legs.anim,
        sent_torso: ps.torso.anim,
    };
    let set = play_flags::OVER_ANY | play_flags::HOLD_FULL | play_flags::ANEW;
    animator.play(ps, Parts::WHOLE, anim, set);
}

/// Starts `anim` on the torso for a weapon shot unless the character is dead
/// or the animation clip is missing.
#[inline]
pub fn begin_torso(ps: &mut MotionState, anims: &AnimTable, anim: Anim, sent: Anim) {
    if ps.flags & motion_flags::DEAD == 0 && !anims.get(anim).missing() {
        ps.begin_torso(anim, sent);
    }
}

/// Returns the torso shot animation for a one-handed or two-handed blaster.
#[inline]
pub fn gun_shot(one_handed: bool) -> Anim {
    if one_handed {
        Anim::BOTH_ATTACK2
    } else {
        Anim::BOTH_ATTACK3
    }
}
/// Returns true when the actor's current animation ignores pain flinches.
#[inline]
pub fn shrugs_off_pain(ps: &MotionState) -> bool {
    use Anim::*;
    let legs = ps.legs.anim;
    anim::is_spin(legs)
        || anim::is_grapple(legs)
        || anim::is_special_move(ps.torso.anim)
        || (anim::is_knockdown(legs) && ps.legs.timer != 0)
        || anim::is_roll(legs)
        || (anim::is_flip(legs)
            && !matches!(
                legs,
                BOTH_ARIAL_LEFT | BOTH_ARIAL_RIGHT | BOTH_CARTWHEEL_LEFT | BOTH_CARTWHEEL_RIGHT
            ))
}

/// Returns true when the body is rolling, flipping, or cartwheeling.
#[inline]
pub fn tumbles(ps: &MotionState) -> bool {
    let legs = ps.legs.anim;
    anim::roll_playing(ps, legs) || anim::is_flip(legs) || anim::is_cartwheel(legs)
}

/// Returns true when walking or standing overrides the current legs animation.
#[inline]
pub fn gait_overrides(legs: Anim, running: bool) -> bool {
    use Anim::*;
    (anim::is_saber_swing_anim(legs) && !anim::is_spin(legs))
        || matches!(
            legs,
            BOTH_SPINATTACK6
                | BOTH_SPINATTACK7
                | BOTH_A1_SPECIAL
                | BOTH_SABERFAST_STANCE
                | BOTH_SABERSLOW_STANCE
                | BOTH_SABERDESANN_STANCE
                | BOTH_SABERTAVION_STANCE
                | BOTH_SABERDUAL_STANCE
                | BOTH_SABERSTAFF_STANCE
                | BOTH_STAND1
                | BOTH_STAND1TO2
                | BOTH_STAND2
                | BOTH_STAND2TO1
                | BOTH_S1_S6
                | BOTH_S6_S1
                | BOTH_S1_S7
                | BOTH_S7_S1
        )
        || (running && matches!(legs, BOTH_PAIN1 | BOTH_PAIN2 | BOTH_PAIN3))
        || anim::is_landing(legs)
}

/// Returns the standing animation for a blade given its lit state and style.
#[inline]
pub fn blade_stance(saber: &SaberState, pair: bool) -> Anim {
    if !saber.on {
        return Anim::BOTH_STAND1;
    }
    if pair && !saber.second_off {
        return Anim::BOTH_SABERDUAL_STANCE;
    }
    match saber.style {
        Some(style) => style.ready_stance(),
        None => Anim::BOTH_STAND2,
    }
}

/// Returns the single-blade transition playback speed for `style` and `anim`.
#[inline]
pub fn play_speed_with_rules(style: Option<Style>, anim: Anim, rules: &::rules::RuleBook) -> f32 {
    if !anim::single_transition(anim) {
        return 1.0;
    }
    match style.map(Style::spec) {
        Some(spec) => match spec.transition_pace {
            TransitionPace::Fast => rules.saber_moves.styles.fast_transitions,
            TransitionPace::Strong => rules.saber_moves.styles.strong_transitions,
            TransitionPace::Normal => 1.0,
        },
        None => 1.0,
    }
}

/// Returns the Flurry speed factor for winding up or transitioning `next`.
#[inline]
fn flurry_speed(
    kit: &Kit,
    style: Option<Style>,
    next: SaberMove,
    rules: &::rules::RuleBook,
) -> f32 {
    let swinging = next.start() || next.transition() || next.ret();
    match style {
        Some(style) if swinging => f32::from(kit.attack_speed_with_rules(style, rules)) / 1000.0,
        _ => 1.0,
    }
}

/// Returns the total saber move playback speed under default rules.
#[inline]
pub fn move_speed(
    duel: Option<&Duel>,
    kit: &Kit,
    style: Option<Style>,
    anim: Anim,
    next: SaberMove,
    now: u64,
) -> f32 {
    move_speed_with_rules(duel, kit, style, anim, next, now, &::rules::DEFAULTS)
}

/// Returns the total saber move playback speed under `rules`.
#[inline]
pub fn move_speed_with_rules(
    duel: Option<&Duel>,
    kit: &Kit,
    style: Option<Style>,
    anim: Anim,
    next: SaberMove,
    now: u64,
    rules: &::rules::RuleBook,
) -> f32 {
    play_speed_with_rules(style, anim, rules)
        * flurry_speed(kit, style, next, rules)
        * duel.map_or(1.0, |d| {
            crate::saber::duel::play_speed_with_rules(d, style, next, now, rules)
        })
}
