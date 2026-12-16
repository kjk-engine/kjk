//! What rendering makes from an area while it loads, off the main thread:
//! the fitted lights, the rain's map and its runoff, the fog's beam maps.
//! The renderer registers a builder for each before the first area loads
//! (`add`). The area's load runs them in the order they were added, after
//! everything else of the area is read, and keeps what each one makes in
//! `LoadedScene::builds`, by its type. A builder reads what the builders
//! before it made from there.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use vfs::Game;

use crate::viewer::LoadedScene;

/// What an area's builders made, one value of each type.
#[derive(Clone, Default)]
pub struct AreaBuilds(HashMap<TypeId, Arc<dyn Any + Send + Sync>>);

impl AreaBuilds {
    /// The value of type `T` a builder made, if one did.
    pub fn get<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.0.get(&TypeId::of::<T>())?.downcast_ref()
    }

    /// The value of type `T` a builder made, shared.
    pub fn shared<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        Arc::clone(self.0.get(&TypeId::of::<T>())?).downcast().ok()
    }

    /// Keeps `value` in place of any value of its type.
    pub fn insert(&mut self, value: Arc<dyn Any + Send + Sync>) {
        self.0.insert((*value).type_id(), value);
    }

    /// Forgets the value of type `T`.
    pub fn remove<T: Any + Send + Sync>(&mut self) {
        self.0.remove(&TypeId::of::<T>());
    }
}

/// One builder: its name in the load's laps, and what it makes from the
/// area as loaded so far. `None` when the area has nothing for it.
#[derive(Clone, Copy)]
pub struct AreaBuilder {
    pub name: &'static str,
    pub build: fn(&LoadedScene, Game) -> Option<Arc<dyn Any + Send + Sync>>,
}

static BUILDERS: RwLock<Vec<AreaBuilder>> = RwLock::new(Vec::new());

/// Adds `builder` after those already added. A builder of the same name
/// is added once, so a program may register its renderer twice.
pub fn add(builder: AreaBuilder) {
    let mut builders = BUILDERS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !builders.iter().any(|known| known.name == builder.name) {
        builders.push(builder);
    }
}

/// Runs every builder on `scene`, in order, and keeps what each makes.
pub(crate) fn run(scene: &mut LoadedScene, game: Game, laps: &mut crate::launch_times::Laps) {
    let builders = BUILDERS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if builders.is_empty() {
        static TOLD: std::sync::Once = std::sync::Once::new();
        TOLD.call_once(|| {
            bevy::log::warn!(
                "no area builders are registered (`runtime::register_area_builders`): areas load \
                 without the rain map, the runoff, the fitted lights and the fog's beam maps"
            );
        });
    }
    for builder in builders {
        if let Some(value) = (builder.build)(scene, game) {
            scene.builds.insert(value);
        }
        laps.lap(builder.name);
    }
}
