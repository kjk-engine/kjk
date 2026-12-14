//! Lag compensation pose history (`sim_world::history`) and its
//! `post.history` recording system.

use bevy_ecs::prelude::*;

use super::{Avatar, Clock, Fighting, Id, Object, Player, body, bulk_of, in_party, object_bulk};
use crate::instance::Instances;
use crate::snapshot::Snapshot;

pub use sim_world::history::REWIND_MS;
pub(super) use sim_world::history::{Fence, History, Stand};

/// Seeds a [`History`] from `snapshot` and `instances`.
pub(super) fn starting(snapshot: &Snapshot, instances: &Instances) -> History {
    History::from_entries(snapshot.tick, snapshot_entries(snapshot, instances))
}

/// Resets `history` in place from `snapshot` and `instances`.
pub(super) fn reset_starting(history: &mut History, snapshot: &Snapshot, instances: &Instances) {
    history.reset_entries(snapshot.tick, snapshot_entries(snapshot, instances));
}

fn snapshot_entries<'a>(
    snapshot: &'a Snapshot,
    instances: &'a Instances,
) -> impl Iterator<Item = (crate::snapshot::SimId, Option<collision::Body>, bool)> + 'a {
    snapshot.entities.iter().filter_map(move |entity| {
        let (Some(player), Some(fighter)) = (entity.player, entity.fighter) else {
            return None;
        };
        Some((
            entity.id,
            fighter
                .alive()
                .then(|| body(entity.id, &player, bulk_of(instances.of_entity(entity)))),
            snapshot.in_party(entity),
        ))
    })
}

/// Records this step's bodies at the end of an authority tick (`post.history`).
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
