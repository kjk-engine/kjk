//! The check that every ship of kjk can dock at every other one whose port takes it. A player flies
//! each pair together, and the hulls of the two are in the way as in the game.

use std::collections::BTreeSet;
use std::sync::Arc;

use collision::BoxWorld;
use sim::Command;
use sim::probe::check;
use sim_core::quat::{DVec3, dot};
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{Contact, RigidState, vehicle_buttons};
use vehicle_api::{DockPort, VehicleCatalog, VehicleDef};

use crate::docks::level_of;
use crate::{Drive, TICKS_A_SECOND, holding, of_both_games, soles};

/// How far apart the two ports are at first, in metres: straight in front of the port of the other
/// ship, to its side and up. No pilot flies exactly along the middle.
const START_M: DVec3 = [6.0, 0.5, 0.3];

/// How close the hulls have to let the two ports come, in metres. A port reaches 3 m, so a pilot
/// has 1 m to spare.
const CLOSE_M: f64 = 2.0;

/// The ship comes closer with about this speed, in metres per second.
const SLOW_M_S: f64 = 1.9;

/// A ship that comes no closer for so many ticks has met the hull of the other one.
const STOPS: u64 = TICKS_A_SECOND;

/// A ship and one of its ports.
type Own<'c> = (&'c VehicleDef, DockPort);

/// Two ships in empty space. The player flies the first one, and nobody is in the other one.
struct Pair<'c> {
    drive: Drive,
    ship: Own<'c>,
    other: Own<'c>,
    there: SimId,
}

/// The name of a vehicle without that of its mod, with the name of the port.
fn name((vehicle, port): Own<'_>) -> String {
    let own = vehicle.name.rsplit('/').next().unwrap_or(&vehicle.name);
    let port = &vehicle.hardpoints[usize::from(port.number)].name;
    format!("{own} ({port})")
}

impl<'c> Pair<'c> {
    fn new(
        catalog: &'c Arc<VehicleCatalog>,
        ship: Own<'c>,
        other: Own<'c>,
    ) -> Result<Self, String> {
        let seat = ship.0.pilot_seat().ok_or("nobody can fly the ship")?;
        let held = ship.1.held_by(&other.1).ok_or("a port is too far away")?;
        let level = level_of("void", BoxWorld::new(), catalog);
        let mut drive = Drive::in_level(level, true)?;
        let player = soles(&drive.character()?).map(f64::from);
        // The player is at the seat of the pilot, and the other ship is not turned.
        let to_seat = held.rot.turn(ship.0.seats[seat].record.at.map(f64::from));
        let away = other.1.at.rot.turn(START_M);
        let to_ship = held.pos.metres();
        let at: DVec3 = std::array::from_fn(|axis| player[axis] - to_seat[axis]);
        let there = std::array::from_fn(|axis| at[axis] - to_ship[axis] - away[axis]);
        let mut parts = 0;
        let mut put = |vehicle: &VehicleDef, at: DVec3, rot: DetQuat| {
            let at = CraftPos::from_metres(at).ok_or("the place is out of reach")?;
            let body = RigidState::at(at, rot);
            let craft = catalog.new_craft(vehicle, body, Medium::Vacuum, || {
                parts += 1;
                PartInstanceId(parts)
            });
            let id = (drive.universe).spawn_craft_in_cell(crate::CELL, &craft);
            id.ok_or("no number is left")
        };
        let own = put(ship.0, at, held.rot)?;
        let there = put(other.0, there, DetQuat::IDENTITY)?;
        drive.craft = own;
        let seat = u8::try_from(seat).map_err(|error| error.to_string())?;
        drive.enter(seat);
        drive.seated(seat)?;
        Ok(Self {
            drive,
            ship,
            other,
            there,
        })
    }

    /// The way from the port of the ship to that of the other one, in metres, and how fast it gets
    /// shorter, in metres per second.
    fn way(&mut self) -> Result<(DVec3, f64), String> {
        let own = self.drive.body()?.body;
        let other = self.drive.universe.craft(self.there);
        let other = other
            .and_then(|craft| craft.body)
            .ok_or("the other ship is gone")?
            .body;
        let port_at = |body: &RigidState, port: &DockPort| {
            let (at, to_port) = (body.pos.metres(), body.rot.turn(port.at.pos.metres()));
            std::array::from_fn::<f64, 3, _>(|axis| at[axis] + to_port[axis])
        };
        let (from, to) = (port_at(&own, &self.ship.1), port_at(&other, &self.other.1));
        let speed: DVec3 =
            std::array::from_fn(|axis| f64::from(own.vel[axis]) - f64::from(other.vel[axis]));
        let out = own.rot.turn(self.ship.1.out());
        Ok((
            std::array::from_fn(|axis| to[axis] - from[axis]),
            dot(speed, out),
        ))
    }

    fn gap(&mut self) -> Result<f64, String> {
        let (way, _) = self.way()?;
        Ok(dot(way, way).sqrt())
    }

    /// The ship flies slowly in the direction in which its port looks, until the ports are close or
    /// a hull stops it. The answer is how close the ports came, in metres.
    fn comes_close(&mut self) -> Result<f64, String> {
        let [ahead, left, _] = self.ship.1.out();
        let (mut push, mut nearest, mut since) = (0.0_f64, f64::INFINITY, 0);
        while since < STOPS && nearest > 1.0 {
            let (_, speed) = self.way()?;
            push += if speed < SLOW_M_S { 0.5 } else { -0.5 };
            push = push.clamp(0.0, 127.0);
            let command = Command {
                forward: (ahead * push) as i8,
                right: (-left * push) as i8,
                ..Command::default()
            };
            self.drive.step(command, None);
            let gap = self.gap()?;
            since += 1;
            if gap < nearest - 0.01 {
                (nearest, since) = (gap, 0);
            }
        }
        Ok(nearest)
    }

    /// How close the ports came before the pilot pressed the key, in metres. The other ship has
    /// then drawn the ship to its port.
    fn docks(mut self) -> Result<f64, String> {
        let points = |pair: &mut Self| -> [Option<i32>; 2] {
            let ships = [pair.drive.craft, pair.there];
            ships.map(|id| Some(pair.drive.universe.craft(id)?.systems?.hull))
        };
        let whole = points(&mut self);
        let near = self.comes_close()?;
        let press = holding(Command::default(), vehicle_buttons::DOCK);
        self.drive.step(press, None);
        let contact = self.drive.body()?.contact;
        if contact != Contact::Docked(self.there, self.other.1.number) {
            let told = self.drive.notices();
            return Err(format!("the ports come within {near:.2} m, and {told:?}"));
        }
        for _ in 0..10 * TICKS_A_SECOND {
            if self.gap()? < 0.001 {
                break;
            }
            self.drive.step(Command::default(), None);
        }
        let (gap, left) = (self.gap()?, points(&mut self));
        if gap > 0.001 {
            Err(format!("the ship stays {gap:.2} m away from its place"))
        } else if left != whole {
            Err(format!("the hulls lose points, from {whole:?} to {left:?}"))
        } else if near > CLOSE_M {
            Err(format!("the ports only come within {near:.2} m"))
        } else {
            Ok(near)
        }
    }
}

/// Every ship docks at every other one whose port takes it, with the ships of both games.
pub(crate) fn every_pair() -> Result<String, String> {
    pairs_with(of_both_games()?, |_| true)
}

/// The same for each pair in the `catalogs` with at least one ship that `is_meant`.
pub(crate) fn pairs_with(
    catalogs: impl IntoIterator<Item = VehicleCatalog>,
    is_meant: impl Fn(&VehicleDef) -> bool,
) -> Result<String, String> {
    let (mut done, mut wrong) = (BTreeSet::new(), Vec::new());
    let mut widest = (0.0, String::new());
    for catalog in catalogs {
        let catalog = Arc::new(catalog);
        let flies = |ship: &&VehicleDef| {
            ship.tuning(Medium::Vacuum) != InternId::NONE && ship.pilot_seat().is_some()
        };
        let ports = |ship| VehicleDef::docks(ship).map(move |port| (ship, port));
        for ship in catalog.vehicles().filter(flies).flat_map(ports) {
            for other in catalog.vehicles().flat_map(ports) {
                let names = [ship, other].map(name).join(" at ");
                let is_wanted = other.1.takes(&ship.1) && (is_meant(ship.0) || is_meant(other.0));
                if !is_wanted || !done.insert(names.clone()) {
                    continue;
                }
                match Pair::new(&catalog, ship, other).and_then(Pair::docks) {
                    Ok(near) if near > widest.0 => widest = (near, names),
                    Ok(_) => {}
                    Err(why) => wrong.push(format!("{names}: {why}")),
                }
            }
        }
    }
    check(
        wrong.is_empty() && !done.is_empty(),
        format!(
            "{} pairs were flown together. The hulls keep the ports of {} farthest apart, {:.2} m. Wrong: {wrong:#?}",
            done.len(),
            widest.1,
            widest.0
        ),
    )
}
