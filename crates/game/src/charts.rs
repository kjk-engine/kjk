//! The star systems that the views of the game know.
//!
//! A ship in a galaxy with a generator has charts, which name the sectors around it
//! (`sim_world::travel::Charts`). The level that the views read begins with the star systems of
//! the records alone. This module adds the systems in the charts of the ships that are shown, so
//! the sky, the console and the list of the pilot's goals have them. In the room inside of a ship
//! these are the ships in the cell around it, because the windows show the sky there.

use bevy::prelude::*;
use sim::Snapshot;

use crate::ship_inside;
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};

/// Gives the level that is shown the star systems around the ships that are shown. The level
/// stays the same in every other way, so no view begins anew.
pub(crate) fn follow(
    presented: Res<PresentedSnapshot>,
    own: Option<Res<OwnView>>,
    mut swap: ResMut<SceneSwap>,
) {
    let level = &swap.level;
    if !level.universe().grows() {
        return;
    }
    let own = own.as_deref();
    let shown = if sim::is_inside(level.name()) {
        let around = own.and_then(|own| ship_inside::world_around(own, level));
        around.map(|(around, _)| around)
    } else {
        Some(own.map_or(&presented.0, |own| &own.presented).current())
    };
    // Without the cell around a ship, its room keeps the star systems that it knows.
    let Some(charts) = shown.map(Snapshot::charts) else {
        return;
    };
    if let Some(stars) = level.universe().charted(charts.as_ref()) {
        let swap = swap.bypass_change_detection();
        swap.level = swap.level.clone().with_universe(stars);
    }
}
