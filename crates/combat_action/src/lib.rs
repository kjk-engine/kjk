//! Real-time action combat systems and math plugged into `sim`'s tick schedule
//! through [`sim_world::SimPlugin`].

pub mod bolts;
pub mod fire;
pub mod grapples;
pub mod mind;
pub mod motion;
pub mod sabers;
pub mod stances;
pub mod strikes;

use bevy_ecs::prelude::{Schedule, World};
use sim_world::{CombatStageExt, SimPlugin};

/// Registers the real-time action combat systems into `sim`'s tick schedule.
#[derive(Debug, Default, Clone, Copy)]
pub struct CombatActionPlugin;

impl SimPlugin for CombatActionPlugin {
    fn register_systems(&self, schedule: &mut Schedule) {
        bolts::register(schedule);
        fire::register(schedule);
        strikes::register(schedule);
        grapples::register(schedule);
        motion::register(schedule);
        sabers::register(schedule);
        stances::register(schedule);
    }

    fn combat(&self) -> Option<&dyn CombatStageExt> {
        Some(self)
    }
}

impl CombatStageExt for CombatActionPlugin {
    fn on_mode_switch_cleanup(&self, world: &mut World) {
        grapples::on_mode_switch_cleanup(world);
    }

    fn action_motion(&self) -> Option<&dyn sim_world::ActionMotion> {
        Some(&motion::ActionMotionDriver)
    }

    fn provides_action_combat(&self) -> bool {
        true
    }

    fn action_mind(&self) -> Option<&dyn sim_world::ActionMind> {
        Some(&mind::ActionMindDriver)
    }

    #[cfg(feature = "probes")]
    fn action_mind_probes(&self) -> Option<&dyn sim_world::ActionMindProbes> {
        Some(&mind::ActionMindDriver)
    }

    #[allow(clippy::too_many_arguments)]
    fn strike_block(
        &self,
        rules: (sim_world::SaberRules, bool),
        fighter: &mut sim_world::Fighter,
        ps: &sim_world::MotionState,
        sheet: &sim_world::Sheet,
        blow: sim_world::StrikeBlow,
        now: u64,
        rng: &mut sim_core::SimRng,
        book: &rules::RuleBook,
    ) -> bool {
        sabers::strike_block_with_rules(rules, fighter, ps, sheet, blow, now, rng, book)
    }

    #[allow(clippy::too_many_arguments)]
    fn seen_cuts(
        &self,
        anims: &sim_world::motion::AnimTable,
        ps: &sim_world::MotionState,
        sheet: &sim_world::Sheet,
        before: &sim_world::Fighter,
        now: &sim_world::Fighter,
        now_ms: u64,
        bodies: &[collision::Body],
        walled: &dyn Fn(f32, sim_world::math::Vec3, sim_world::math::Vec3) -> bool,
        book: &rules::RuleBook,
    ) -> Vec<(
        sim_core::SimId,
        sim_world::math::Vec3,
        sim_world::math::Vec3,
    )> {
        sabers::seen_cuts_with_rules(anims, ps, sheet, before, now, now_ms, bodies, walled, book)
    }

    #[cfg(feature = "probes")]
    fn lock_opening(
        &self,
        kind: u8,
        att: sim_world::Style,
        def: sim_world::Style,
    ) -> Option<sim_world::LockOpening> {
        sabers::lock_opening(kind, att, def)
    }
}
