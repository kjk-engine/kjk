//! How often the characters of a cell act. In the room inside of a ship and in open space only
//! the characters nearest to a player act in every tick. The others act in every fifth tick,
//! and then they move for five ticks at once. The characters of players always act in every
//! tick. An area has no such limit, because KOTOR's own areas are built for it.
//!
//! Each cell steps on a thread of its own, so the limit counts for each cell alone. A recording
//! of one cell therefore replays without the others.

use std::collections::BTreeSet;

use bevy_ecs::prelude::*;
use sim_world::craft::{Attached, CellPhysics};

use super::{Avatar, Clock, Fighting, Id, Player, RuleBookRes};
use crate::kept::KeepsQueries as _;
use crate::{SimId, math};

/// The characters that do not act in every tick. They are found again before each tick, so no
/// snapshot has them.
#[derive(Resource, Debug, Default)]
pub(super) struct Slow {
    who: BTreeSet<SimId>,
    /// They act once in so many ticks.
    every: u32,
}

impl Slow {
    /// The clock for the character `id` in this tick. There is none when the character does not
    /// act in it. A slow character gets the time of all the ticks since it acted last.
    pub(super) fn clock(&self, id: SimId, clock: &Clock) -> Option<Clock> {
        if !self.who.contains(&id) {
            return Some(*clock);
        }
        let is_turn = (clock.tick + u64::from(id.0)).is_multiple_of(u64::from(self.every.max(1)));
        is_turn.then(|| Clock {
            msec: clock.msec * self.every.max(1),
            ..*clock
        })
    }
}

/// Finds the characters that do not act in every tick, before the tick begins.
pub(super) fn choose(world: &mut World) {
    let mut slow = Slow::default();
    if world.resource::<CellPhysics>().slows_people {
        let rules = &world.resource::<RuleBookRes>().0.space.cells;
        let most = usize::try_from(rules.most_lively).unwrap_or(usize::MAX);
        slow.every = u32::try_from(rules.slow_every).unwrap_or(1);
        // Who sits in a ship does not move alone.
        let mut people =
            world.kept_filtered::<(&Id, Option<&Avatar>, &Player, &Fighting), Without<Attached>>();
        let mut others = Vec::new();
        let mut players = Vec::new();
        for (id, avatar, body, fighting) in people.iter(world) {
            match avatar {
                Some(_) => players.push(body.0.origin),
                None if fighting.0.alive() => others.push((id.0, body.0.origin)),
                None => {}
            }
        }
        let room = most.saturating_sub(players.len());
        if others.len() > room {
            let far = |at: [f32; 3]| {
                (players.iter())
                    .map(|player| {
                        let way = math::sub(at, *player);
                        way.iter().map(|part| part * part).sum::<f32>()
                    })
                    .min_by(f32::total_cmp)
                    .unwrap_or(0.0)
            };
            let mut by_distance: Vec<(f32, SimId)> =
                others.into_iter().map(|(id, at)| (far(at), id)).collect();
            by_distance.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            slow.who = by_distance
                .split_off(room)
                .into_iter()
                .map(|(_, id)| id)
                .collect();
        }
    }
    world.insert_resource(slow);
}
