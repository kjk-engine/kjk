//! The proof of a fight with a whole crew. Three players share a freighter over a bad
//! connection. The first one flies it, and the second one fires the turret on top. The
//! third one leaves the engineer's seat, walks through the ship and repairs the damaged
//! parts by hand. The ship comes from another fight, so there is enough to do. Three
//! enemies attack it.
//!
//! The players know only what their computers were sent. [`Rig`] compares every snapshot
//! that these rebuild with the host's own world, and it repeats the whole recording.

use std::sync::Arc;

use collision::{BoxWorld, Solid};
use net::probes::Probes;
use sim::action::Action;
use sim::math::atan2_deg;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Seat, TickInput, WorldConfig, buttons};
use sim_core::math::{Vec3, dot, mad, sub};
use sim_core::{InternId, Medium, PartInstanceId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, CraftSystems, RigidState};
use vehicle_api::{HardpointDef, aimed, apart, meeting};

use crate::crew::{Crew, Doing, Fighting, StandUp, Walk, craft_in, later, to};
use crate::docks::{ABOARD, FLOOR_M, Voyage, frame_of, level_of};
use crate::turrets::{FREIGHTER, aboard_of};
use crate::{CELL as SPACE, COURIER, Drive, empty_module, vehicles};

/// The places of the players besides the pilot, which are their seats in the session.
const GUNNER: usize = 1;
const ENGINEER: usize = 2;
const PLAYERS: usize = 3;

/// The seats of the freighter that they sit in.
const TOP: u8 = 2;
const ENGINEERS_SEAT: u8 = 4;

/// The number of the top gun among the parts of the freighter.
const TOP_GUN: u8 = 1;

/// The AI pilot that comes with kjk.
const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// Where the enemies are at first, in metres from the ship along its axes.
const ENEMIES_M: [[f64; 3]; 3] = [
    [1_800.0, 300.0, 200.0],
    [2_200.0, -900.0, 400.0],
    [2_600.0, 1_200.0, 300.0],
];

/// The hull points of each enemy. A whole courier has 1,800.
const ENEMY_HULL: i32 = 400;

/// What is left of the parts before the fight, in thousandths.
const WORN: [(&str, u16); 2] = [("engine", 200), ("shield", 0)];

/// A crew can repair a part up to so many thousandths.
const MOST: u16 = 750;

/// The gunner fires when the turret points this near to the right direction, in degrees.
const FIRES_DEG: f32 = 0.6;

/// The deck of the freighter.
fn deck() -> BoxWorld {
    BoxWorld::new().with(Solid::level(
        [-16.0, -8.0, FLOOR_M - 0.5],
        [17.0, 8.0, FLOOR_M],
    ))
}

/// All three sit in the freighter in open space.
fn gather() -> Result<Crew, String> {
    let catalog = Arc::new(vehicles()?);
    let space = level_of("void", BoxWorld::new(), &catalog).with_module(empty_module()?);
    let drive = Drive::with_seats(space.clone(), true, PLAYERS as u8)?;
    let mut drive = aboard_of(drive, 0, 0.0)?.drive;
    let vehicle = drive.craft;
    let mut input = TickInput::default();
    for (player, seat) in [(GUNNER, TOP), (ENGINEER, ENGINEERS_SEAT)] {
        input.act(Seat(player as u8), Action::EnterSeat { vehicle, seat });
    }
    drive.tick(&input);
    let now = drive.snapshot()?;
    let seats = craft_in(&now, vehicle).and_then(|craft| craft.seats.as_ref());
    let taken = seats.map_or(0, |seats| {
        let taken = seats.0.iter().filter(|seat| seat.occupant.is_some());
        taken.count()
    });
    if taken != PLAYERS {
        return Err(format!("{taken} players have a seat"));
    }
    let cell = drive.universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(vehicle, |craft| {
        let parts = (craft.systems.iter_mut()).flat_map(|systems| &mut systems.parts);
        for part in parts {
            let worn = (WORN.iter()).find(|(at, _)| InternId::of(at) == part.hardpoint);
            part.integrity = worn.map_or(part.integrity, |(_, integrity)| *integrity);
        }
    });
    let inside = level_of("inside", deck(), &catalog);
    (drive.universe).activate_cell(
        ABOARD,
        frame_of(ABOARD, vehicle),
        inside.clone(),
        WorldConfig::one_seat(),
    )?;
    // There is no station in this check.
    let voyage = Voyage {
        drive,
        station: SimId(0),
    };
    let levels = [(SPACE, space), (ABOARD, inside)].into();
    Ok(Crew::begin(voyage, catalog, levels, PLAYERS as u8))
}

/// Puts the enemies in front of the ship. They look at it.
fn meet(crew: &mut Crew) -> Result<Vec<SimId>, String> {
    let (catalog, ship) = (Arc::clone(&crew.catalog), crew.ship);
    crew.rig.change(|universe| {
        let own = (universe.craft(ship).and_then(|craft| craft.body)).ok_or("no ship")?;
        let def = (catalog.vehicle(InternId::of(COURIER))).ok_or("no such vehicle")?;
        let mut parts = 100;
        (ENEMIES_M.iter())
            .map(|way| {
                let at = own
                    .body
                    .pos
                    .past(own.body.rot.turn(*way))
                    .ok_or("too far")?;
                let back = vehicle_api::turned([180.0, 0.0, 0.0]);
                let body = RigidState::at(at, own.body.rot.after(back));
                let mut craft = catalog.new_craft(def, body, Medium::Vacuum, || {
                    parts += 1;
                    PartInstanceId(parts)
                });
                crate::guns::only_guns(&catalog, &mut craft);
                if let Some(systems) = &mut craft.systems {
                    systems.hull = ENEMY_HULL;
                }
                craft.pilot = Some(CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1));
                (universe.spawn_craft_in_cell(SPACE, &craft)).ok_or("no number is left".into())
            })
            .collect()
    })
}

/// The systems of the ship as the player `player` sees them.
fn systems(crew: &Crew, player: usize) -> Option<&CraftSystems> {
    craft_in(crew.sees(player, SPACE)?, crew.ship)?
        .systems
        .as_ref()
}

/// The hardpoint of the freighter with the name `name`.
fn hardpoint<'c>(crew: &'c Crew, name: &str) -> Option<&'c HardpointDef> {
    let vehicle = crew.catalog.vehicle(InternId::of(FREIGHTER))?;
    (vehicle.hardpoints.iter()).find(|hardpoint| hardpoint.name == name)
}

/// The second player aims the top turret ahead of the nearest enemy that it can reach.
fn fires(crew: &Crew, foes: &[SimId]) -> Option<Command> {
    let space = crew.sees(GUNNER, SPACE)?;
    let late = crew.late(GUNNER, SPACE);
    let ship = craft_in(space, crew.ship)?;
    let own = later(&ship.body?.body, late);
    let gun = hardpoint(crew, "turret_top")?;
    let shot = &crew
        .catalog
        .gun(InternId::of("kjk.vehicles:part/twin_laser_turret"))?
        .shot
        .record;
    let reach = shot.speed_m_s * shot.life_ms as f32 / 1_000.0;
    let at = own.point(gun.record.at);
    let from = sim_core::CraftPos::from_metres(at)?;
    let mut nearest: Option<(f32, Vec3)> = None;
    for foe in foes {
        let Some(craft) = craft_in(space, *foe) else {
            continue;
        };
        if (craft.systems.as_ref()).is_none_or(|systems| systems.hull == 0) {
            continue;
        }
        let body = later(&craft.body?.body, late);
        let way = body.pos.minus(from);
        let away = sub(body.vel, own.velocity_at(gun.record.at));
        let meets = mad(way, meeting(way, away, shot.speed_m_s), away);
        let far = dot(meets, meets).sqrt();
        let along = own.rot.inverse().turn_f32(meets.map(|part| part / far));
        let is_nearer = nearest.is_none_or(|(least, _)| far < least);
        if gun.turned_to(along).1 && is_nearer {
            nearest = Some((far, meets));
        }
    }
    let (far, meets) = nearest?;
    let flat = meets[0].hypot(meets[1]);
    let (up, left) = (atan2_deg(meets[2], flat), atan2_deg(meets[1], meets[0]));
    let aim = aimed(ship.seats.as_ref()?.0[usize::from(TOP)].aim);
    let along = own.rot.inverse().turn_f32(meets.map(|part| part / far));
    let is_on = far < reach * 0.8 && apart(aim, along) < FIRES_DEG;
    Some(Command {
        angles: view_angles(-up, left),
        buttons: if is_on { buttons::ATTACK } else { 0 },
        ..Command::default()
    })
}

/// The third player repairs the part that is damaged the most of those with a repair
/// spot, then the next one.
struct Repairing {
    stand_up: StandUp,
    /// The part that the player works on or walks to.
    part: Option<(&'static str, Walk)>,
}

impl Repairing {
    fn next(&mut self, crew: &Crew) -> Doing {
        if crew.own(ENGINEER).is_none_or(|own| own.cell != ABOARD) {
            return self.stand_up.next(crew);
        }
        let Some(systems) = systems(crew, ENGINEER) else {
            return Doing::default();
        };
        let left = |name: &str| {
            let id = InternId::of(name);
            let part = systems.parts.iter().find(|part| part.hardpoint == id);
            part.map_or(MOST, |part| part.integrity)
        };
        if (self.part.as_ref()).is_none_or(|(name, _)| left(name) >= MOST) {
            let worst = (WORN.iter().map(|(name, _)| *name))
                .filter(|name| left(name) < MOST)
                .min_by_key(|name| left(name));
            self.part = worst.and_then(|name| {
                let [x, y, _] = hardpoint(crew, name)?.record.repair_at?;
                Some((name, Walk::of(ENGINEER, &[to([x, y])])))
            });
        }
        let Some((_, walk)) = &mut self.part else {
            return Doing::done();
        };
        let walks = walk.next(crew);
        if !walks.is_done {
            return walks;
        }
        Doing::steers(Command {
            buttons: buttons::USE_HELD,
            ..Command::default()
        })
    }
}

/// What the host's world says about the fight.
#[derive(Default)]
struct Watched {
    /// When a shot of the top turret was seen last, and how many there were.
    last_shot: u64,
    shots: u32,
}

impl Watched {
    fn look(&mut self, crew: &Crew) {
        let Some(world) = crew.rig.world(SPACE) else {
            return;
        };
        let fresh = (world.shots.iter()).filter(|shot| {
            shot.shooter == crew.ship && shot.gun == TOP_GUN && shot.start_ms > self.last_shot
        });
        self.shots += fresh.count() as u32;
        self.last_shot = world.time_ms.max(self.last_shot);
    }
}

/// The parts of the ship on the host, in the order of [`WORN`], and its hull.
fn on_host(crew: &Crew) -> Result<([u16; 2], i32), String> {
    let world = crew.rig.world(SPACE).ok_or("space does not run")?;
    let systems = (craft_in(world, crew.ship).and_then(|craft| craft.systems.as_ref()))
        .ok_or("the ship is gone")?;
    let part = |name: &str| {
        let id = InternId::of(name);
        let part = systems.parts.iter().find(|part| part.hardpoint == id);
        part.map_or(0, |part| part.integrity)
    };
    Ok((WORN.map(|(name, _)| part(name)), systems.hull))
}

fn plays() -> Result<String, String> {
    let mut crew = gather()?;
    crew.rig.wait_for("everybody has open space", |rig: &_| {
        (0..PLAYERS as u8).all(|seat| rig.is_live(seat, SPACE))
    });
    let foes = meet(&mut crew)?;
    let (start, whole) = on_host(&crew)?;
    let mut watched = Watched::default();
    let mut pilots: Vec<Fighting> = (foes.iter())
        .map(|foe| Fighting::new(*foe, &crew.catalog))
        .collect::<Result<_, _>>()?;
    let mut repairing = Repairing {
        stand_up: StandUp::of(ENGINEER),
        part: None,
    };
    let (mut won_s, mut frames) = (0.0, 0_u32);
    let took = crew.play("the fight", 240.0, |crew| {
        watched.look(crew);
        frames += 1;
        // The pilot takes the enemies one after the other.
        let mut flies = Doing::done();
        while let Some(pilot) = pilots.first_mut() {
            flies = pilot.next(crew)?;
            if !flies.is_done {
                break;
            }
            pilots.remove(0);
        }
        let is_won = pilots.is_empty();
        if is_won && won_s == 0.0 {
            won_s = f64::from(frames) * crate::crew::FRAME_S;
        }
        let shoots = Doing {
            command: fires(crew, &foes).unwrap_or_else(Command::default),
            is_done: is_won,
            ..Doing::default()
        };
        Ok([flies, shoots, repairing.next(crew)])
    })?;
    let (end, hull) = on_host(&crew)?;
    let is_inside = crew.rig.home(ENGINEER as u8) == Some(ABOARD);
    let sent = crew.sent();
    let said = format!(
        "the last of {} enemies was out of action after {won_s:.0} s, and the repairs were done after {took:.0} s. The second player fired {} shots. The engine went from {}‰ to {}‰ and the shield generator from {}‰ to {}‰. The ship has {hull} of {whole} hull points left. {sent:.0?} KB/s to the players",
        foes.len(),
        watched.shots,
        start[0],
        end[0],
        start[1],
        end[1],
    );
    let fine = end == [MOST; 2] && watched.shots > 20 && hull > 0 && is_inside;
    let mut probes = Probes::default();
    crew.rig
        .end(&mut probes, "a crew of three", "", fine, &said);
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The probe group `a crew in a fight`.
pub fn probes() -> Checks {
    vec![(
        "three players fly a freighter, fire its turret and repair it in one fight",
        plays(),
    )]
}
