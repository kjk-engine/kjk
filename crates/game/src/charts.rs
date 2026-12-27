//! The star systems that the views of the game know.
//!
//! A ship in a galaxy with a generator has charts, which name the sectors around it
//! (`sim_world::travel::Charts`). The level that the views read begins with the star systems of
//! the records alone. This module adds the systems in the charts of the ships that are shown, so
//! the sky, the console and the list of the pilot's goals have them.

use bevy::prelude::*;

use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};

/// Gives the level that is shown the star systems around the ships that are shown. The level
/// stays the same in every other way, so no view begins anew.
pub(crate) fn follow(
    presented: Res<PresentedSnapshot>,
    own: Option<Res<OwnView>>,
    mut swap: ResMut<SceneSwap>,
) {
    if !swap.level.universe().grows() {
        return;
    }
    let shown = own.as_ref().map_or(&presented.0, |own| &own.presented);
    let charts = shown.current().charts();
    if let Some(stars) = swap.level.universe().charted(charts.as_ref()) {
        let swap = swap.bypass_change_detection();
        swap.level = swap.level.clone().with_universe(stars);
    }
}
