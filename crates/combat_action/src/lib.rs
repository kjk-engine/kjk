//! Real-time action combat systems and math plugged into `sim`'s tick schedule
//! through [`sim_world::StagePlugin`].

pub mod bolts;
pub mod fire;
pub mod grapples;
pub mod mind;
pub mod motion;
pub mod sabers;
pub mod stances;
pub mod strikes;

use bevy_ecs::prelude::{Schedule, World};
use sim_world::StagePlugin;

/// Registers the real-time action combat systems into `sim`'s tick schedule.
#[derive(Debug, Default, Clone, Copy)]
pub struct CombatActionPlugin;

impl StagePlugin for CombatActionPlugin {
    fn register_systems(&self, schedule: &mut Schedule) {
        bolts::register(schedule);
        fire::register(schedule);
        strikes::register(schedule);
        grapples::register(schedule);
        motion::register(schedule);
        sabers::register(schedule);
        mind::register(schedule);
        stances::register(schedule);
    }

    fn on_mode_switch_cleanup(&self, world: &mut World) {
        strikes::on_mode_switch_cleanup(world);
        grapples::on_mode_switch_cleanup(world);
    }

    fn action_motion(&self) -> Option<&dyn sim_world::ActionMotion> {
        Some(&motion::ActionMotionDriver)
    }

    fn action_mind(&self) -> Option<&dyn sim_world::ActionMind> {
        Some(&mind::ActionMindDriver)
    }
}
