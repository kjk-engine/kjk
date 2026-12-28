//! What rendering makes from an area while it loads, off the main thread:
//! the fitted lights, the rain's map and its runoff, the fog's beam maps.
//! The game's builders and those of the rendering systems in crates of
//! their own (`systems::SystemCrate::area_builders`) are installed once,
//! before the first area loads (`runtime::install`). The area's load runs
//! them after everything else of the area is read, and keeps what each one
//! makes in `LoadedScene::builds`, by its type. A builder reads what the
//! builders it names in `after` made from there, and runs after them.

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

/// One builder: its name in the load's laps, the builders whose results
/// it reads, and what it makes from the area as loaded so far. `None` when
/// the area has nothing for it.
#[derive(Clone, Copy)]
pub struct AreaBuilder {
    pub name: &'static str,
    /// The names of the builders it reads, which run before it. The rain's
    /// runoff reads the rain's map, so it names `"rain map"`.
    pub after: &'static [&'static str],
    pub build: fn(&LoadedScene, Game) -> Option<Arc<dyn Any + Send + Sync>>,
}

static BUILDERS: RwLock<Vec<AreaBuilder>> = RwLock::new(Vec::new());

/// The builders of each owner (the game, then each system by its name), in
/// an order where each runs after every builder it names in `after`.
/// Builders keep the order they were given in where `after` allows it. An
/// error names the owner and the builder when a builder names one that no
/// owner has, when two builders share a name, or when builders wait on
/// each other in a cycle.
pub fn ordered<'a>(
    owners: impl IntoIterator<Item = (&'a str, &'a [AreaBuilder])>,
) -> Result<Vec<AreaBuilder>, String> {
    let all: Vec<(&str, AreaBuilder)> = owners
        .into_iter()
        .flat_map(|(owner, builders)| builders.iter().map(move |builder| (owner, *builder)))
        .collect();
    for (at, (owner, builder)) in all.iter().enumerate() {
        if let Some((other, _)) = all[..at]
            .iter()
            .find(|(_, known)| known.name == builder.name)
        {
            return Err(format!(
                "{owner}'s builder \"{}\" has the name of a builder of {other}",
                builder.name
            ));
        }
        if let Some(missing) = builder
            .after
            .iter()
            .find(|name| !all.iter().any(|(_, known)| known.name == **name))
        {
            return Err(format!(
                "{owner}'s builder \"{}\" runs after \"{missing}\", which no system and not the game has",
                builder.name
            ));
        }
    }
    let mut order: Vec<AreaBuilder> = Vec::with_capacity(all.len());
    while order.len() < all.len() {
        let next = all.iter().find(|(_, builder)| {
            !order.iter().any(|done| done.name == builder.name)
                && builder
                    .after
                    .iter()
                    .all(|name| order.iter().any(|done| done.name == *name))
        });
        match next {
            Some((_, builder)) => order.push(*builder),
            None => {
                let waiting: Vec<String> = all
                    .iter()
                    .filter(|(_, builder)| !order.iter().any(|done| done.name == builder.name))
                    .map(|(owner, builder)| format!("{owner}'s \"{}\"", builder.name))
                    .collect();
                return Err(format!(
                    "these builders wait on each other in a cycle: {}",
                    waiting.join(", ")
                ));
            }
        }
    }
    Ok(order)
}

/// The builders every area's load runs, in their order (`ordered`).
pub(crate) fn install(order: Vec<AreaBuilder>) {
    *BUILDERS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = order;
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
                "no area builders are installed (`runtime::install`): areas load \
                 without the rain map, the runoff, the fitted lights and the fog's beam maps"
            );
        });
    }
    for builder in builders {
        if rules::task_budget::is_cancelled() {
            break;
        }
        if let Some(value) = (builder.build)(scene, game) {
            scene.builds.insert(value);
        }
        laps.lap(builder.name);
    }
}

/// The probes of the builders' order (`kjk sim probes`, group "area
/// builders"), on builders made here that build nothing.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    fn none(_: &LoadedScene, _: Game) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }
    let builder = |name, after| AreaBuilder {
        name,
        after,
        build: none,
    };
    let names = |order: Result<Vec<AreaBuilder>, String>| {
        order.map(|order| order.iter().map(|builder| builder.name).collect::<Vec<_>>())
    };
    let game = [
        builder("rain", &[]),
        builder("rain_runoff", &["rain"]),
        builder("fitted_lights", &[]),
        builder("fog_beams", &["fitted_lights"]),
    ];
    let fog = [builder("fog", &["fog_beams", "rain"])];
    let early = [builder("early", &[])];
    let sorted = names(ordered([("the game", &game[..]), ("fog", &fog[..])]));
    let late_first = names(ordered([("fog", &fog[..]), ("the game", &game[..])]));
    let in_given_order = names(ordered([("the game", &game[..]), ("early", &early[..])]));
    let unknown = ordered([("rain", &[builder("splashes", &["puddles"])][..])]).err();
    let cycle = ordered([("fog", &[builder("a", &["b"]), builder("b", &["a"])][..])]).err();
    let twice = ordered([("the game", &game[..]), ("rain", &game[..1])]).err();
    vec![
        (
            "a builder runs after the builders it names, whatever the order given",
            check(
                sorted.as_deref()
                    == Ok(&["rain", "rain_runoff", "fitted_lights", "fog_beams", "fog"][..])
                    && late_first.as_deref()
                        == Ok(&["rain", "rain_runoff", "fitted_lights", "fog_beams", "fog"][..]),
                format!("{sorted:?}, given fog first {late_first:?}"),
            ),
        ),
        (
            "builders that name none keep the order given",
            check(
                in_given_order.as_deref()
                    == Ok(&["rain", "rain_runoff", "fitted_lights", "fog_beams", "early"][..]),
                format!("{in_given_order:?}"),
            ),
        ),
        (
            "a builder that names one nobody has is refused, with its system",
            check(
                unknown.as_deref().is_some_and(|why| {
                    why.contains("rain's builder \"splashes\"") && why.contains("\"puddles\"")
                }),
                format!("{unknown:?}"),
            ),
        ),
        (
            "builders that wait on each other are refused",
            check(
                cycle
                    .as_deref()
                    .is_some_and(|why| why.contains("cycle") && why.contains("fog's \"a\"")),
                format!("{cycle:?}"),
            ),
        ),
        (
            "two builders of one name are refused",
            check(
                twice
                    .as_deref()
                    .is_some_and(|why| why.contains("rain's builder \"rain\"")),
                format!("{twice:?}"),
            ),
        ),
    ]
}
