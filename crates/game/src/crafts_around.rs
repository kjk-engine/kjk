//! Whether vehicles, ships, open space or doorways into another cell are around the player.
//!
//! An ordinary area of KOTOR has none of them. The systems that show them are in the set
//! [`CraftViews`], which does not run there. So such an area takes no more time than without them.
//!
//! When the last ship is gone, the set runs on for [`GOES_ON_S`]. In this time the views take away
//! what they have made, and the pieces of a ship that broke up fade.

use bevy::prelude::*;
use sim::{Level, Snapshot};

use crate::active_scenes::ActiveScenes;
use crate::doorways::{SeenDoorways, ShutDoorways};
use crate::hatches::Hatch;
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};
use crate::vehicle_use::VehicleUse;

/// How long the systems run on after the last craft is gone, in seconds of the game. A piece of a
/// ship that broke up is there for up to 35 seconds.
const GOES_ON_S: f32 = 60.0;

/// The systems that have something to do only when [`around`] says so.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CraftViews;

/// The same for the systems of `Update` that run after a new scene is spawned.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkyViews;

pub struct CraftsAroundPlugin;

impl Plugin for CraftsAroundPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(First, CraftViews.run_if(around))
            .configure_sets(PreUpdate, CraftViews.run_if(around))
            .configure_sets(
                Update,
                (
                    CraftViews.run_if(around),
                    SkyViews.after(crate::scene::SceneSpawn).run_if(around),
                ),
            )
            .configure_sets(PostUpdate, CraftViews.run_if(around))
            .configure_sets(Last, CraftViews.run_if(around));
    }
}

/// Open space, the room inside of a ship, and the port of a planet or a station.
fn is_in_galaxy(level: &Level) -> bool {
    level.is_open_space() || sim::is_inside(level.name()) || server_port::is_port(level.name())
}

/// Whether the views of vehicles, ships, open space and doorways have something to do. The host's
/// snapshots for a frame come in `PreUpdate`, so `Update` and `PostUpdate` already know a ship in the
/// frame in which it comes.
#[allow(clippy::type_complexity)]
fn around(
    (presented, own): (Option<Res<PresentedSnapshot>>, Option<Res<OwnView>>),
    (swap, scenes): (Option<Res<SceneSwap>>, Option<Res<ActiveScenes>>),
    (doorways, shut, hatch): (
        Option<Res<SeenDoorways>>,
        Option<Res<ShutDoorways>>,
        Option<Res<Hatch>>,
    ),
    used: Option<Res<VehicleUse>>,
    time: Res<Time>,
    mut until: Local<Option<f32>>,
) -> bool {
    let has_crafts =
        |snapshot: &Snapshot| !snapshot.crafts.is_empty() || !snapshot.shots.is_empty();
    let is_around = presented.is_some_and(|presented| has_crafts(presented.0.current()))
        || own.is_some_and(|own| {
            !own.others.is_empty() || !own.ports.is_empty() || has_crafts(own.presented.current())
        })
        || doorways.is_some_and(|doorways| !doorways.0.is_empty())
        || shut.is_some_and(|shut| !shut.0.is_empty())
        || hatch.is_some_and(|hatch| hatch.0.is_some())
        || used.is_some_and(|used| used.was_asked())
        || swap.is_some_and(|swap| is_in_galaxy(&swap.level))
        || scenes.is_some_and(|scenes| {
            let shown = scenes.primary_entry();
            shown.is_some_and(|shown| shown.scene.sky_at.is_some())
        });
    let now = time.elapsed_secs();
    if is_around {
        *until = Some(now + GOES_ON_S);
    }
    until.is_some_and(|until| now < until)
}
