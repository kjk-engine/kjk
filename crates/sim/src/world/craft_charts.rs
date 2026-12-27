//! The star systems that a cell knows.
//!
//! A generator fills a galaxy with more systems than a computer can hold. The level of a cell
//! therefore has only the systems of the records, and those in the charts of the ships in the
//! cell ([`Charts`]). The universe gives a ship its charts (`universe_charts`). The charts are a
//! part of the ship, so a saved game and a client find the same systems.

use std::sync::Arc;

use bevy_ecs::prelude::{Entity, World};
use sim_core::SimId;
use sim_world::Id;
use sim_world::travel::{Charts, GeneratedGalaxies};
use space_api::UniverseCatalog;

use super::{SimWorld, Static};
use crate::Snapshot;

/// The sectors in all of the charts.
fn joined<'a>(all: impl Iterator<Item = &'a Charts>) -> Option<Arc<GeneratedGalaxies>> {
    let mut charts: Option<Arc<GeneratedGalaxies>> = None;
    for Charts(own) in all {
        match &mut charts {
            None => charts = Some(Arc::clone(own)),
            Some(known) if known == own => {}
            Some(known) => Arc::make_mut(known).join(own),
        }
    }
    charts
}

impl Snapshot {
    /// The sectors in the charts of the ships in this cell. A view finds the star systems of
    /// the cell with them ([`UniverseCatalog::charted`]).
    pub fn charts(&self) -> Option<Arc<GeneratedGalaxies>> {
        joined((self.crafts.iter()).filter_map(|(_, craft)| craft.charts.as_ref()))
    }
}

impl SimWorld {
    /// Lets the level of this cell know the star systems in the charts of its ships.
    pub(crate) fn follow_charts(&mut self) {
        let Some(mut all) = self.world.try_query::<&Charts>() else {
            return;
        };
        let charts = joined(all.iter(&self.world));
        if let Some(stars) = self.level().universe().charted(charts.as_ref()) {
            self.set_stars(stars);
        }
    }

    /// The level of this cell has the star systems `stars` from now on.
    pub(crate) fn set_stars(&mut self, stars: Arc<UniverseCatalog>) {
        let level = &mut self.world.resource_mut::<Static>().0;
        *level = level.clone().with_universe(stars);
    }
}

/// The charts of the ship `id`.
pub(crate) fn of(world: &mut World, id: SimId) -> Option<Arc<GeneratedGalaxies>> {
    let mut all = world.query::<(&Id, &Charts)>();
    let own = (all.iter(world)).find(|(own, _)| own.0 == id);
    own.map(|(_, charts)| Arc::clone(&charts.0))
}

/// Gives the ship `id` other charts, or takes them away.
pub(crate) fn put(world: &mut World, id: SimId, charts: Option<Arc<GeneratedGalaxies>>) {
    let mut all = world.query::<(Entity, &Id)>();
    let found = (all.iter(world)).find(|(_, own)| own.0 == id);
    let Some((entity, _)) = found else {
        return;
    };
    let mut ship = world.entity_mut(entity);
    match charts {
        Some(charts) => {
            ship.insert(Charts(charts));
        }
        None => {
            ship.remove::<Charts>();
        }
    }
}
