//! Lag compensation pose history (`sim_world::History`) wired to `sim`'s
//! `Snapshot` and `Instances`, plus the end-of-step `remember` system.

use bevy_ecs::prelude::*;

pub use sim_world::REWIND_MS;
pub(super) use sim_world::{Fence, History, Stand};

use super::{Avatar, Clock, Fighting, Id, Object, Player, body, bulk_of, in_party, object_bulk};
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

/// Records this step's actor bodies as the last system of an authority step.
#[allow(clippy::type_complexity)]
pub(super) fn remember(
    clock: Res<Clock>,
    mut history: ResMut<History>,
    actors: Query<(&Id, Option<&Avatar>, Option<&Object>, &Player, &Fighting)>,
) {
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
