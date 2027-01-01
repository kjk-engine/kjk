//! How vehicles and ships look to the player.
//!
//! - [`looks`] gives every craft the model of its record. A craft without a
//!   model, or with one that the game does not have, is drawn as the boxes of
//!   its hull.
//! - [`moving`] turns the wheels of vehicles and moves the legs of walkers.
//! - [`pieces`] cuts the model of a ship that breaks up into pieces that drift apart.
//! - [`shots`] draws what the guns of vehicles fire, with a flash where it hits,
//!   and asks for the sounds of both.
//! - [`trails`] draws the light behind engines and boosters and the other effects of parts.
//! - [`tows`] draws the tow lines between ships and what they tow.
//! - [`jumps`] draws the streaks of light that fly past a ship while it jumps.
//! - [`riders`] puts each character in a seat where the seat is drawn.
//! - [`hud`] says which key enters a vehicle nearby and which key docks, shows the
//!   speed and the hull to the character who steers, and marks where the guns
//!   point and where the other vehicles are. It also writes the `core.vehicle.*`
//!   values for the layouts of screens and for mods.
//! - [`hud_parts`] has the lines about the power and the parts of the own vehicle.
//!
//! What the keys do in a seat and where the camera stands is in
//! `kjk_game::vehicle_use`. This crate only draws. The vehicles ([`VehicleDrawingPlugin`]) and
//! the lines on the screen ([`VehicleHudPlugin`]) are two plugins, so a project can have the
//! first one with a screen of its own.

pub mod boxes;
mod hud;
mod hud_parts;
mod jumps;
mod looks;
mod moving;
pub mod outside;
mod pieces;
mod riders;
mod shots;
mod tows;
mod trails;

#[cfg(feature = "probes")]
pub use hud::probes as hint_probes;
#[cfg(feature = "probes")]
pub use looks::probes as look_probes;
#[cfg(feature = "probes")]
pub use pieces::probes as piece_probes;
#[cfg(feature = "probes")]
pub use riders::probes as rider_probes;
#[cfg(feature = "probes")]
pub use trails::probes as trail_probes;

use bevy::camera::CameraUpdateSystems;
use bevy::prelude::*;
use bevy::ui::UiSystems;
use kjk_game::crafts_around::CraftViews;
use kjk_game::exterior_sun::{SunShines, SunlitRooms};
use kjk_game::hud_api::{OwnView, PlayViewDrawn, PresentedSnapshot};
use kjk_game::model_spawn::RenderHub;
use kjk_game::space_bodies::{FarCrafts, ShipsPlaced, SpaceSky};
use kjk_game::teardown::{self, SessionResources};

/// The vehicles and ships in the picture, drawn by the rendering hub `H`. It also writes the
/// values `core.vehicle.*` for layouts and mods, also when there is no [`VehicleHudPlugin`].
pub struct VehicleDrawingPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for VehicleDrawingPlugin<H> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<H: RenderHub> Plugin for VehicleDrawingPlugin<H> {
    fn build(&self, app: &mut App) {
        teardown::add(app, teardown::Step::PlayEffects, looks::uninstall);
        app.init_resource::<looks::Looks>()
            .init_session_resource::<riders::SeatedBodies>()
            .init_session_resource::<shots::Shots>()
            .init_session_resource::<pieces::Pieces>()
            .init_session_resource::<jumps::Streaks>()
            .init_session_resource::<tows::Lines>()
            .init_session_resource::<trails::Trails>()
            .init_resource::<SunlitRooms>()
            .init_session_resource::<SpaceSky>()
            .init_session_resource::<FarCrafts>()
            .add_systems(
                PostUpdate,
                (
                    looks::load::<H>,
                    looks::place.in_set(ShipsPlaced),
                    riders::sit,
                    shots::draw::<H>,
                    pieces::draw::<H>,
                    tows::draw::<H>,
                    trails::draw::<H>,
                    trails::animate::<H>,
                    jumps::draw::<H>.run_if(resource_exists::<OwnView>),
                )
                    .chain()
                    .in_set(CraftViews)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .after(PlayViewDrawn)
                    .before(SunShines)
                    .before(TransformSystems::Propagate),
            )
            .add_systems(
                Update,
                hud::values
                    .in_set(CraftViews)
                    .run_if(resource_exists::<PresentedSnapshot>),
            );
    }
}

/// The lines and the marks about vehicles on the screen.
pub struct VehicleHudPlugin;

impl Plugin for VehicleHudPlugin {
    fn build(&self, app: &mut App) {
        teardown::add(app, teardown::Step::Fights, hud::uninstall);
        app.init_resource::<hud::HudLayout>()
            .add_systems(
                Update,
                (
                    hud::read_layout,
                    (hud::enter, hud::dock, hud::speed, hud::found, hud::messages)
                        .run_if(resource_exists::<PresentedSnapshot>),
                )
                    .chain()
                    .in_set(CraftViews),
            )
            .add_systems(
                PostUpdate,
                // The camera and the ships now have their places in the picture of this frame. The
                // marks are put over them, and the layout of the screen comes after that.
                (hud::marks, hud::screen)
                    .chain()
                    .in_set(CraftViews)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .after(TransformSystems::Propagate)
                    .after(CameraUpdateSystems)
                    .before(UiSystems::Prepare),
            )
            .add_systems(
                Update,
                hud::clear
                    .in_set(CraftViews)
                    .run_if(not(resource_exists::<PresentedSnapshot>)),
            );
    }
}
