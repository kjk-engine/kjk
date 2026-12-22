//! Stance set picks (`pre.stances`) and single-blade melee feat style
//! switches (`pre.feat_styles`).

mod feat_styles;

use bevy_ecs::prelude::*;

use sim_world::stances::{InstanceNames, SEAT, playing};
use sim_world::{
    Avatar, Benched, CombatAction, CombatLevel, Fighting, Id, LEADER_SEAT, Object, PcSeats, PcSlot,
    Rules, SeatActions, Stage, StageSet, in_party, own_seat,
};

/// Registers `pre.stances` and `pre.feat_styles` into `schedule`.
pub(crate) fn register(schedule: &mut Schedule) {
    schedule.add_systems(picks.in_set(StageSet(Stage::PreStances)));
    schedule.add_systems(feat_styles::feat_styles.in_set(StageSet(Stage::PreFeatStyles)));
}

/// Applies each seat's `PickStance` action under MDA in a level with stance
/// sets, queueing the chosen set or the fighter's table row when `set == 0`.
#[allow(clippy::type_complexity)]
pub(crate) fn picks(
    actions: Res<SeatActions>,
    rules: Res<Rules>,
    level: Res<CombatLevel>,
    names: Res<InstanceNames>,
    pc_seats: Res<PcSeats>,
    mut fighters: Query<(
        &Id,
        Option<&Avatar>,
        Option<&Benched>,
        Option<&PcSlot>,
        Option<&Object>,
        &mut Fighting,
    )>,
) {
    let Some(sets) = playing(rules.0, &level.anims) else {
        return;
    };
    for (seat, action) in &actions.0 {
        let CombatAction::PickStance { whom, set } = *action else {
            continue;
        };
        if usize::from(set) > sets.len() {
            continue;
        }
        let Some((_, avatar, benched, slot, object, mut fighting)) =
            fighters.iter_mut().find(|(id, ..)| id.0 == whom)
        else {
            continue;
        };
        let own = own_seat(&pc_seats, avatar, benched, slot);
        let allowed = own == Some(*seat) || (*seat == LEADER_SEAT && in_party(avatar, &fighting.0));
        if !allowed {
            continue;
        }
        let picked = match set {
            0 => {
                // Every player character (`PcSlot`) uses the player's
                // stance row. That includes a guest's character that no
                // seat is bound to, which follows the party.
                let (template, tag, player) = match (own.is_some() || slot.is_some(), object) {
                    (true, _) => SEAT,
                    (false, Some(object)) => names.object_named(object),
                    (false, None) => sim_world::stances::NOBODY,
                };
                sets.row_for(template, tag, player)
            }
            set => set,
        };
        fighting.0.stance_queued = Some(picked);
    }
}
