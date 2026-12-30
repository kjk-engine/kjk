//! What a player in a pod sees through its port.
//!
//! An escape pod or a boarding pod has no inside where somebody could stand. While it is at a port
//! of a ship with rooms, or at a port that leads into an area, the player in a seat of it looks
//! through the port. The host tells where the port leads (`CraftAtPort::hatch`). This makes a
//! doorway of it ([`SeenDoorways`]), which moves with the pod. So the other cell and the people in
//! it are drawn as behind every other doorway.
//!
//! The camera is then at the eyes of the player in the seat (`vehicle_use::seat_camera`), and the
//! walls of the pod are drawn around it (`vehicle_api::VehicleDef::cabin`). The view
//! turns to the port once when the port opens ([`look`]). It stops when the player turns the view.
//! With the key for seats the player goes through the port, and with the key for docking the pod
//! leaves it. The seat then has its usual camera again.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use sim::craft::RigidState;
use sim::{CraftPos, DetQuat, Opening, SimId};

use crate::doorways::{SeenDoorway, SeenDoorways};
use crate::pad::Actions;
use crate::settings::MouseFeel;
use crate::sim_host::{OwnSeat, OwnView, PresentedSnapshot, grabbed, mouse_look};
use crate::vehicle_use::{self, DrawnCraft, DrawnCrafts, Seated, VehicleUse};

/// How fast the view turns to the port. When it is one degree away, it turns with this many
/// degrees in a second.
const TURNS_HZ: f32 = 4.0;

/// The view looks through the port when it is within this angle, in degrees.
const THERE_DEG: f32 = 1.0;

/// The player looks elsewhere when the player's own mouse or pad has turned the view by this angle
/// while the view turns to the port, in degrees. A hand that rests on a mouse moves it a little.
const AWAY_DEG: f32 = 5.0;

/// The open port of the craft in which the player sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Open {
    pub craft: SimId,
    /// The way and the opening lead to the axes of the craft.
    opening: Opening,
}

/// The open port of the player's craft in this frame. There is none on foot, in a vehicle with an
/// inside and away from a port.
#[derive(Resource, Debug, Default, PartialEq)]
pub struct Hatch(pub(crate) Option<Open>);

impl Open {
    /// What the host told of the craft in which the player sits.
    fn of(own: &OwnView, seated: Option<&Seated>) -> Option<Open> {
        let craft = seated?.vehicle;
        let told = own.ports.iter().find(|told| told.craft == craft)?;
        Some(Open {
            craft,
            opening: told.looks_out()?,
        })
    }

    /// The doorway when the craft is drawn as `craft`.
    fn doorway(&self, craft: &DrawnCraft) -> Option<SeenDoorway> {
        let at = CraftPos::from_metres(craft.exact.to_array())?;
        let rot = DetQuat::nearest(craft.rot.to_array().map(f64::from));
        let seen = self.opening.seen_with(&RigidState::at(at, rot))?;
        Some(SeenDoorway::from(&seen))
    }

    /// The direction out of the port along the axes of the area, when the craft is drawn as
    /// `craft`.
    fn out(&self, craft: &DrawnCraft) -> [f32; 3] {
        let out = self.opening.at.turn([1.0, 0.0, 0.0]);
        (craft.rot * Vec3::from_array(out)).to_array()
    }
}

impl Hatch {
    /// Whether the player sits in `craft` and looks through its port. The walls around the seat are
    /// drawn then ([`vehicle_api::VehicleDef::cabin`]).
    pub fn is_open_in(&self, craft: SimId) -> bool {
        self.0.is_some_and(|open| open.craft == craft)
    }

    /// Adds the port to `doorways`, which are those of the cell with the craft. The snapshots are
    /// those of this frame.
    pub fn show(
        &mut self,
        (own, presented): (&OwnView, &PresentedSnapshot),
        seated: Option<&Seated>,
        (catalog, doorways): (&vehicle_api::VehicleCatalog, &mut SeenDoorways),
    ) {
        let open = Open::of(own, seated);
        if self.0 != open {
            self.0 = open;
        }
        let Some((open, seated)) = open.zip(seated) else {
            return;
        };
        // The player's own computer moves the craft that the player steers.
        let shown = match seated.steers {
            true => &own.presented,
            false => &presented.0,
        };
        let moment = (shown.previous(), shown.current(), shown.alpha());
        let craft = vehicle_use::between(catalog, moment, open.craft);
        if let Some(doorway) = craft.and_then(|craft| open.doorway(&craft)) {
            let all = &mut doorways.0;
            let at = all.partition_point(|other| other.portal < doorway.portal);
            all.insert(at, doorway);
        }
    }
}

/// Puts the port where the craft is drawn in this frame. The picture and the camera then fit
/// together also when the ship flies fast.
pub(crate) fn follow(
    (hatch, crafts): (Res<Hatch>, Res<DrawnCrafts>),
    mut doorways: ResMut<SeenDoorways>,
) {
    let Some(open) = &hatch.0 else {
        return;
    };
    let drawn = crafts.0.get(&open.craft);
    let Some(now) = drawn.and_then(|craft| open.doorway(craft)) else {
        return;
    };
    let has = |doorway: &SeenDoorway| doorway.portal == now.portal;
    if let Some(at) = doorways.0.iter().position(has)
        && doorways.0[at] != now
    {
        doorways.0[at] = now;
    }
}

/// How the view turns to a port that has just opened.
#[derive(Resource, Debug, Default, PartialEq)]
pub(crate) struct Turning {
    /// The craft whose port the view has turned to, or turns to now.
    craft: Option<SimId>,
    /// How far the player has turned the view since the port opened, in degrees to the right and
    /// down. There is none when the view does not turn to the port any more.
    moved: Option<Vec2>,
}

impl Turning {
    /// The turn of the view in a frame of `seconds`, in degrees to the right and down. `open` is
    /// the craft with an open port and the turn that is left until the player looks through it.
    /// `own` is the turn of the player in this frame.
    fn step(&mut self, open: Option<(SimId, Vec2)>, own: Vec2, seconds: f32) -> Vec2 {
        let craft = open.map(|(craft, _)| craft);
        if self.craft != craft {
            *self = Turning {
                craft,
                moved: craft.map(|_| Vec2::ZERO),
            };
        }
        let Some(((_, way), before)) = open.zip(self.moved) else {
            return Vec2::ZERO;
        };
        let moved = before + own;
        if way.length() < THERE_DEG || moved.length() > AWAY_DEG {
            self.moved = None;
            return Vec2::ZERO;
        }
        self.moved = Some(moved);
        way * (1.0 - (-TURNS_HZ * seconds).exp())
    }
}

/// The mouse and the pad of the player.
#[derive(SystemParam)]
pub(crate) struct Hands<'w, 's> {
    motion: Option<Res<'w, AccumulatedMouseMotion>>,
    feel: Option<Res<'w, MouseFeel>>,
    windows: Query<'w, 's, &'static CursorOptions, With<PrimaryWindow>>,
    actions: Option<Res<'w, Actions>>,
}

impl Hands<'_, '_> {
    /// How far they turn the view in this frame, in degrees to the right and down.
    fn turn(&self) -> Vec2 {
        let mouse = mouse_look(
            self.motion.as_deref(),
            self.feel.as_deref(),
            grabbed(&self.windows),
        );
        let pad = self.actions.as_deref();
        mouse + pad.map_or(Vec2::ZERO, |actions| actions.turn + actions.look)
    }
}

/// Tells the seat whether its port is open, and turns the view to the port once. It runs after
/// `vehicle_use::take_keys`.
pub(crate) fn look(
    (hatch, crafts): (Res<Hatch>, Res<DrawnCrafts>),
    (own, seat, time): (Res<OwnView>, Res<OwnSeat>, Res<Time>),
    hands: Hands,
    mut used: ResMut<VehicleUse>,
    mut turning: ResMut<Turning>,
) {
    let vehicle = used.seated.map(|seated| seated.vehicle);
    let open = hatch.0.filter(|open| Some(open.craft) == vehicle);
    if used.looks_out != open.is_some() {
        used.looks_out = open.is_some();
    }
    let way = open.and_then(|open| {
        let out = open.out(crafts.0.get(&open.craft)?);
        let way = vehicle_use::turn_to(own.presented.current(), seat.0, out)?;
        Some((open.craft, way))
    });
    let turn = turning.step(way, hands.turn(), time.delta_secs());
    if turn != Vec2::ZERO {
        used.turned += turn;
    }
}

#[cfg(feature = "probes")]
#[path = "hatches_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
