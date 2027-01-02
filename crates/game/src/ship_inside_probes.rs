//! Checks of the ships that somebody sees out of the windows of a room, while the character goes
//! through the port of a station and the camera follows.

use std::sync::Arc;

use bevy::math::{DVec3, Vec2};
use net::session::client::CellPicture;
use sim::probe::{Checks, check};
use sim::{Presented, RigidXform};
use vehicle_fixtures::ports::{AtBerth, Side, at_berth};

use super::add_others;
use crate::doorway_walls::WallsBehind;
use crate::doorways::{SeenDoorway, affine};
use crate::sim_host::OwnView;
use crate::vehicle_shots::DrawnShots;
use crate::vehicle_use::DrawnCrafts;

/// Two places are the same when they are not farther apart than this, in metres.
const SAME_M: f64 = 0.01;

/// The cells behind the doorway for somebody on the side `here`, as the client has them.
fn seen_from(berth: &AtBerth, here: Side) -> Result<(OwnView, WallsBehind, RigidXform), String> {
    let there = berth.side(here.other());
    let way = berth.way(here.other(), here);
    let out = berth.out(here).ok_or("the station is too far away")?;
    let doorway = SeenDoorway {
        portal: berth.portal,
        cell: there.cell,
        way,
        at: affine(berth.opening(here)),
        half: Vec2::new(0.8, 1.25),
    };
    let picture = |cell, snapshot, way| CellPicture {
        cell,
        shown: Presented::shared(Arc::clone(snapshot)),
        way,
    };
    let mut own = super::view_in_area(Arc::clone(&berth.side(here).snapshot), Vec::new());
    own.others = vec![
        picture(berth.space.cell, &berth.space.snapshot, out),
        picture(there.cell, &there.snapshot, way),
    ];
    let mut walls = WallsBehind::default();
    walls.show([(doorway, &there.level, Arc::clone(&there.snapshot))]);
    Ok((own, walls, out))
}

/// How far the station is drawn from its place, in metres, while the character is on the side
/// `here` and the camera is on the side `camera`. There is none when the station is not drawn. The
/// other answer says whether the hull of the own ship is drawn.
fn drawn(berth: &AtBerth, here: Side, camera: Side) -> Result<(Option<f64>, bool), String> {
    let (own, walls, out) = seen_from(berth, here)?;
    let camera_in = match here == camera {
        true => None,
        false => Some(walls.get(berth.portal).ok_or("there is no doorway")?),
    };
    let (mut crafts, mut shots) = (DrawnCrafts::default(), DrawnShots::default());
    let cells = (&berth.side(here).level, Some(&walls));
    let in_space = |cell| cell == berth.space.cell;
    add_others(&own, cells, camera_in, in_space, (&mut crafts, &mut shots));
    let body = berth.space.snapshot.crafts.iter();
    let mut body = body.filter(|(id, _)| *id == berth.station);
    let at = body.next().and_then(|(_, craft)| craft.body);
    let at = at.ok_or("there is no station")?.body.pos;
    let at = out.apply_craft(at).ok_or("the station is too far away")?;
    let away = |craft: &crate::vehicle_use::DrawnCraft| {
        craft.exact.distance(DVec3::from_array(at.metres()))
    };
    let station = crafts.0.get(&berth.station).map(away);
    Ok((station, crafts.0.contains_key(&berth.ship)))
}

/// The camera is behind the character. So the station stays outside of the windows of the ship until
/// the camera has left the ship too, and on the way back it is there when the camera comes in.
fn station_outside() -> Result<String, String> {
    let berth = at_berth()?;
    let (ship, area) = (Side::Ship, Side::Area);
    let views = [(ship, ship), (area, ship), (area, area), (ship, area)];
    let mut found = Vec::new();
    for (character, camera) in views {
        found.push(drawn(&berth, character, camera)?);
    }
    let there =
        |(station, own): (Option<f64>, bool)| station.is_some_and(|away| away < SAME_M) && !own;
    let none = (None, false);
    check(
        there(found[0]) && there(found[1]) && found[2..] == [none, none],
        format!(
            "how far off the station is drawn, and whether the hull of the own ship is drawn, for the character and the camera in the ship, only the camera in the ship, both in the area, and only the camera in the area: {found:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![(
        "a station outside of the windows during a step into it",
        station_outside(),
    )]
}
