//! Real-time weapon and lightsaber motion steps implementing
//! [`sim_world::ActionMotion`].

mod saber;
mod weapon;

use std::ops::{Deref, DerefMut};

use bevy_ecs::schedule::Schedule;
use sim_world::motion::{ActionMotion, Arms, MotionStepCtx};

/// Registers no standalone schedule systems because motion runs inside
/// `sim::motion::Move` through [`ActionMotion`].
pub(crate) fn register(_schedule: &mut Schedule) {}

/// Concrete [`ActionMotion`] implementation for real-time combat.
pub struct ActionMotionDriver;

impl ActionMotion for ActionMotionDriver {
    #[inline]
    fn weapon_keys(&self, ctx: &mut MotionStepCtx<'_>, arms: &Arms<'_>) -> bool {
        Step(ctx).weapon_keys(arms)
    }

    #[inline]
    fn special_move_keys(&self, ctx: &mut MotionStepCtx<'_>, arms: &Arms<'_>) -> bool {
        Step(ctx).special_move_keys(arms)
    }

    #[inline]
    fn saber_speed(&self, ctx: &MotionStepCtx<'_>, arms: &Arms<'_>, speed: f32) -> f32 {
        weapon::saber_speed(ctx, arms, speed)
    }

    #[inline]
    fn weapon_step(&self, ctx: &mut MotionStepCtx<'_>, arms: &mut Arms<'_>, hands_busy: bool) {
        Step(ctx).weapon_step(arms, hands_busy);
    }
}

/// Thin wrapper around [`MotionStepCtx`] for weapon and saber step methods.
pub(super) struct Step<'a, 'b>(pub(super) &'b mut MotionStepCtx<'a>);

impl<'a> Deref for Step<'a, '_> {
    type Target = MotionStepCtx<'a>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.0
    }
}

impl DerefMut for Step<'_, '_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0
    }
}
