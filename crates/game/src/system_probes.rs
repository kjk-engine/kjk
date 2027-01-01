//! Checks that the systems of a plugin can start.
//!
//! A system that asks for the same data twice compiles, and Bevy stops the program with the error
//! B0002 when it builds the schedule of the system. Nothing before the first frame of the game
//! finds this. [`conflicts`] builds the schedules without a window and without a graphics card.

use std::any::TypeId;
use std::panic::{AssertUnwindSafe, catch_unwind};

use bevy::ecs::schedule::Schedules;
use bevy::prelude::*;
use sim::probe::check;

/// Adds the systems of `add` to an empty app and builds every schedule. The answer is how many
/// systems were built, without the steps that Bevy adds by itself, and what Bevy says about those
/// that cannot start. Bevy stops at the first such system of a schedule.
pub fn conflicts(add: impl FnOnce(&mut App)) -> (usize, Vec<String>) {
    let mut app = App::new();
    let mut wrong = Vec::new();
    if let Err(why) = catch_unwind(AssertUnwindSafe(|| add(&mut app))) {
        wrong.push(format!("the plugins cannot be added: {}", text_of(&*why)));
    }
    let world = app.world_mut();
    let Some(mut schedules) = world.remove_resource::<Schedules>() else {
        return (0, vec!["the app has no schedules".into()]);
    };
    let mut count = 0;
    for (label, schedule) in schedules.iter_mut() {
        match catch_unwind(AssertUnwindSafe(|| schedule.initialize(world))) {
            Ok(Ok(_)) => count += own_systems(schedule),
            Ok(Err(why)) => wrong.push(format!("{label:?}: {why:?}")),
            Err(why) => wrong.push(format!("{label:?}: {}", text_of(&*why))),
        }
    }
    (count, wrong)
}

/// How many systems a built schedule has. Bevy adds steps of its own between two systems when the
/// second one has to see what the first one asked for ([`ApplyDeferred`]). They belong to no plugin,
/// and two plugins together can have more of them than each one alone, so they do not count.
fn own_systems(schedule: &Schedule) -> usize {
    let is_own = |system: &dyn System<In = (), Out = ()>| {
        system.system_type() != TypeId::of::<ApplyDeferred>()
    };
    schedule.systems().map_or(0, |systems| {
        systems.filter(|(_, system)| is_own(&***system)).count()
    })
}

/// What a panic says.
fn text_of(why: &(dyn std::any::Any + Send)) -> String {
    let text = why.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| why.downcast_ref::<&str>().copied());
    text.unwrap_or("a panic without a text").to_string()
}

/// How many systems `add` has.
pub fn systems_of(add: impl FnOnce(&mut App)) -> usize {
    conflicts(add).0
}

/// Every system of `add` can start.
pub fn can_start(add: impl FnOnce(&mut App)) -> Result<String, String> {
    let (count, wrong) = conflicts(add);
    check(
        count > 0 && wrong.is_empty(),
        format!("{count} systems were built. Wrong: {wrong:?}"),
    )
}

/// The systems of this crate for vehicles, ships and space.
pub fn vehicles(app: &mut App) {
    app.add_plugins((
        crate::crafts_around::CraftsAroundPlugin,
        crate::vehicle_use::VehicleUsePlugin,
        crate::space_view::SpaceViewPlugin,
        crate::port_sky::PortSkyPlugin,
        crate::landing_view::LandingViewPlugin,
        crate::ship_inside::ShipInsidePlugin,
        crate::exterior_sun::ExteriorSunPlugin,
    ))
    .add_systems(Update, crate::ship_sounds::play);
}

#[derive(Resource, Default)]
struct Twice;

/// A system that asks for the same resource twice is found.
pub fn finds_a_conflict() -> Result<String, String> {
    fn asks_twice(_: ResMut<Twice>, _: ResMut<Twice>) {}
    let (_, wrong) = conflicts(|app| {
        app.add_systems(Update, asks_twice);
    });
    let is_found = wrong.len() == 1 && wrong[0].contains("B0002");
    check(is_found, format!("the conflicts are {wrong:?}"))
}
