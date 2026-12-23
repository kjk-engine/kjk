//! Lag compensation pose history (`sim_world::History`) wired to `sim`'s
//! `Snapshot` and `Instances`, plus the end-of-step `remember` system. The crafts
//! have a history of their own (`sim_world::craft_history::CraftHistory`).

use bevy_ecs::prelude::*;

pub(super) use sim_world::History;
pub use sim_world::REWIND_MS;
use sim_world::craft::{CraftBody, CraftMissile};
use sim_world::craft_history::CraftHistory;

use super::{
    Avatar, Clock, Fighting, Id, Object, Player, RuleBookRes, body, bulk_of, in_party, object_bulk,
};
use crate::instance::Instances;
use crate::snapshot::Snapshot;

/// Builds a pose history seeded with the characters in `snapshot`.
pub(super) fn starting(snapshot: &Snapshot, instances: &Instances) -> History {
    let mut history = History::new(snapshot.tick);
    fill_from_snapshot(&mut history, snapshot, instances);
    history
}

/// Resets `history` in place to match [`starting`], reusing existing
/// per-entity buffers across rollback restores.
pub(super) fn reset_starting(history: &mut History, snapshot: &Snapshot, instances: &Instances) {
    history.clear_for(snapshot.tick);
    fill_from_snapshot(history, snapshot, instances);
    history.prune_to_slot(snapshot.tick);
}

fn fill_from_snapshot(history: &mut History, snapshot: &Snapshot, instances: &Instances) {
    for entity in &snapshot.entities {
        if let (Some(player), Some(fighter)) = (entity.player, entity.fighter) {
            history.record(
                snapshot.tick,
                entity.id,
                fighter
                    .alive()
                    .then(|| body(entity.id, &player, bulk_of(instances.of_entity(entity)))),
                snapshot.in_party(entity),
            );
        }
    }
}

/// The history of the crafts in `snapshot`. It starts with that tick.
pub(super) fn crafts_of(snapshot: &Snapshot) -> CraftHistory {
    let mut history = CraftHistory::default();
    let bodies = (snapshot.crafts.iter())
        .filter(|(_, craft)| craft.missile.is_none())
        .filter_map(|(id, craft)| Some((*id, craft.body.as_ref()?.body)));
    history.record((snapshot.tick, snapshot.time_ms), 0, bodies);
    history
}

/// Records this step's actor bodies and crafts as the last system of an authority
/// step.
#[allow(clippy::type_complexity)]
pub(super) fn remember(
    (clock, rulebook): (Res<Clock>, Res<RuleBookRes>),
    (mut history, mut craft_history): (ResMut<History>, ResMut<CraftHistory>),
    actors: Query<(&Id, Option<&Avatar>, Option<&Object>, &Player, &Fighting)>,
    crafts: Query<(&Id, &CraftBody), Without<CraftMissile>>,
) {
    history.fit(clock.msec, &rulebook.0);
    craft_history.record(
        (clock.tick, clock.time_ms),
        rulebook.0.sabers.lag.rewind_ms,
        crafts.iter().map(|(id, craft)| (id.0, craft.body)),
    );
    for (id, avatar, object, player, fighting) in &actors {
        history.record(
            clock.tick,
            id.0,
            fighting
                .0
                .alive()
                .then(|| body(id.0, &player.0, object_bulk(object))),
            in_party(avatar, &fighting.0),
        );
    }
}
