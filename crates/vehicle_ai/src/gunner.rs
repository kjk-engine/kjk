//! How an AI gunner picks its target.

use sim_core::SimId;
use vehicle_api::{GunnerView, Prey, TurretPolicy};

/// The enemy that is the greatest threat: `policy = "threat"`.
///
/// Every enemy gets points from the numbers of the gunner's record: for how close it
/// is, for attacking the gunner's own vehicle, for the damage that it has, and for
/// being the target already. The enemy with the most points is the target.
#[derive(Debug, Clone, Copy, Default)]
pub struct Threat;

impl TurretPolicy for Threat {
    fn id(&self) -> &'static str {
        "threat"
    }

    fn choose(&self, view: &GunnerView<'_>) -> Option<SimId> {
        let record = view.record;
        let points = |prey: &Prey| {
            let attacker = if prey.attacks_us {
                record.attacker
            } else {
                0.0
            };
            let keep = if view.now == Some(prey.id) {
                record.keep
            } else {
                0.0
            };
            record.near * (1.0 - prey.far_share)
                + record.weak * (1.0 - prey.hull_share)
                + attacker
                + keep
        };
        (view.found.iter())
            .map(|prey| (points(prey), prey.id))
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
            .map(|(_, id)| id)
    }
}
