//! Checks of the keys in a vehicle.
//!
//! A character sits in a vehicle of a real simulation. Every tick takes the
//! command that [`steer`] makes from the keys that are held and from where the
//! player looks, as the host's own ticks do.

use std::sync::Arc;

use bevy::math::{DVec3, Vec3};
use bevy::prelude::World;
use net::session::client::CellPicture;
use sim::action::TravelOrder;
use sim::probe::{Checks, check};
use sim::travel::Cruise;
use sim::{Command, RigidXform, UniverseStep, buttons};
use vehicle_probes::{Drive, TICK_MS};

use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};

use super::{
    Action, Actions, Chase, Course, DetQuat, DrawnCraft, Helm, HelmOrder, HelmSide, Key, Look,
    Quat, Seated, Travel, VehicleUse, angles_of, look_view_angles, looking, seated, side_turn,
    steer, turn_rates, turned_on_way,
};

/// How near to the player's view the nose has to be in the end, in degrees.
const NEAR_DEG: f32 = 1.0;
/// How far the nose may swing past the view, in degrees.
const PAST_DEG: f32 = 5.0;

/// The player at the keys of a vehicle.
struct Pilot {
    drive: Drive,
    used: VehicleUse,
    keys: Actions,
    look: Look,
}

impl Pilot {
    fn new(drive: Drive) -> Self {
        Self {
            drive,
            used: VehicleUse::default(),
            keys: Actions::default(),
            look: Look {
                pitch: 0.0,
                yaw: 0.0,
            },
        }
    }

    /// The command of this moment.
    fn command(&mut self) -> Result<Command, String> {
        let snapshot = self.drive.snapshot()?;
        let player = self.drive.player();
        self.used.seated = seated(&snapshot, self.drive.catalog(), player);
        let seated = self.used.seated.ok_or("the player sits in no vehicle")?;
        // `take_keys` turns the view with the keys for left and right.
        let side = side_turn(&seated, &self.keys) * TICK_MS as f32 / 1_000.0;
        self.look.yaw -= side.to_degrees();
        let command = Command::default();
        Ok(steer(
            Some(&self.used),
            &self.keys,
            (self.look, [0.0; 2]),
            command,
        ))
    }

    fn step(&mut self) -> Result<UniverseStep, String> {
        let command = self.command()?;
        Ok(self.drive.step(command, None))
    }

    /// Where the player looks from the vehicle, in degrees to the left of its
    /// nose and up from it, and how far the vehicle leans to its left.
    fn off(&mut self) -> Result<[f32; 3], String> {
        let rot: DetQuat = self.drive.body()?.body.rot;
        let view = look_view_angles(self.look, [0.0; 2]);
        let (forward, _, _) = sim::math::angle_vectors(view);
        let [x, y, z] = rot.inverse().turn_f32(forward);
        let left = rot.turn_f32([0.0, 1.0, 0.0]);
        let up = z.atan2(x.hypot(y));
        Ok([y.atan2(x), up, -left[2].asin()].map(f32::to_degrees))
    }

    /// Runs for `seconds` and returns the most that the vehicle was off to the
    /// other side of the view than at the start.
    fn settle(&mut self, seconds: f32) -> Result<f32, String> {
        let start = self.off()?[0];
        let mut past: f32 = 0.0;
        for _ in 0..(seconds * 1_000.0 / TICK_MS as f32) as u32 {
            self.step()?;
            past = past.max(-self.off()?[0] * start.signum());
        }
        Ok(past)
    }
}

fn follows_view() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(1.0)?;
    pilot.look.yaw += 90.0;
    let past = pilot.settle(3.0)?;
    let [left, ..] = pilot.off()?;
    check(
        left.abs() < NEAR_DEG && past < PAST_DEG,
        format!(
            "3 s after a look to the left by 90 degrees the nose is {left:.2} degrees off, and it swung {past:.2} degrees past"
        ),
    )
}

fn side_keys() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(1.0)?;
    let before = pilot.look.yaw;
    pilot.keys.set_held(Key::Left, true);
    let mut most: f32 = 0.0;
    for _ in 0..2_000 / TICK_MS {
        pilot.step()?;
        most = most.max(pilot.off()?[0].abs());
    }
    let turned = pilot.look.yaw - before;
    pilot.keys.set_held(Key::Left, false);
    pilot.settle(1.5)?;
    let [left, ..] = pilot.off()?;
    check(
        turned > 60.0 && most < 20.0 && left.abs() < NEAR_DEG,
        format!(
            "2 s of the key turned the view by {turned:.0} degrees, the nose was at most {most:.1} degrees behind, and it ended {left:.2} degrees off"
        ),
    )
}

fn ship_follows_view() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.keys.set_held(Key::Forward, true);
    // Up and away from the ground first.
    pilot.look.pitch = -30.0;
    pilot.settle(3.0)?;
    let mut worst = [0.0_f32; 3];
    // To the side, behind the ship, and steeply down and up.
    for (pitch, yaw) in [(-30.0, 90.0), (10.0, -170.0), (60.0, 0.0), (-80.0, 20.0)] {
        pilot.look.pitch = pitch;
        pilot.look.yaw += yaw;
        pilot.settle(8.0)?;
        for (worst, off) in worst.iter_mut().zip(pilot.off()?) {
            *worst = worst.max(off.abs());
        }
    }
    let [left, up, lean] = worst;
    check(
        left < NEAR_DEG && up < NEAR_DEG && lean < NEAR_DEG,
        format!(
            "8 s after each of four looks the nose is at most {left:.2} degrees to the side and {up:.2} degrees up or down of the view, and the ship leans by at most {lean:.2} degrees"
        ),
    )
}

/// The press of the use key that got the character into the seat does not get
/// it out again, and the next one does.
fn use_key() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Use, true);
    let first = pilot.command()?.buttons & buttons::USE != 0;
    pilot.used.use_was_up = true;
    let next = pilot.command()?.buttons & buttons::USE != 0;
    check(
        !first && next,
        format!("the first press leaves: {first}, the next press leaves: {next}"),
    )
}

/// The attack button and the walking keys do nothing for a passenger, and on
/// foot the command stays as it is.
fn others() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::riding()?);
    pilot.keys.set_held(Key::Forward, true);
    let walks = Command {
        forward: 127,
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let view = (pilot.look, [0.0; 2]);
    let on_foot = steer(Some(&VehicleUse::default()), &pilot.keys, view, walks);
    pilot.command()?;
    let mut rides = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let rates = turn_rates(&rides, [0.0, 90.0, 0.0], 0.0);
    rides.steers = false;
    pilot.used.seated = Some(rides);
    let passenger = steer(Some(&pilot.used), &pilot.keys, view, walks);
    check(
        on_foot == walks
            && passenger.forward == 0
            && passenger.buttons == 0
            && passenger.vehicle_axes == Default::default()
            && rates == [0.0, 1.0, 0.0],
        format!(
            "a passenger sends {} forward and the buttons {:#x}, and a pilot who looks 90 degrees to the left asks for the turn {rates:?}",
            passenger.forward, passenger.buttons
        ),
    )
}

/// A ship with an order flies on by itself: neither the view nor a throttle that stays
/// where it is ends the order. A key that moves the ship ends it. The second key goes
/// through the sides of the ship.
fn helm() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(2.0)?;
    pilot.keys.set_held(Key::Forward, false);
    let command = pilot.command()?;
    let seated = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let order = seated.told(0);
    pilot.drive.step(command, Some(Action::OrderHelm(order)));
    let nose = |pilot: &mut Pilot| -> Result<Vec3, String> {
        let rot = pilot.drive.body()?.body.rot;
        Ok(Vec3::from_array(rot.turn_f32([1.0, 0.0, 0.0])))
    };
    let before = nose(&mut pilot)?;
    pilot.used.flight.throttle = Some(0.5);
    pilot.look.yaw += 90.0;
    // The ship would reach the wall of this level after 4 s.
    pilot.settle(3.0)?;
    let ordered = pilot.used.seated.and_then(|seated| seated.helm);
    let turned = nose(&mut pilot)?.angle_between(before).to_degrees();
    let speed = Vec3::from_array(pilot.drive.body()?.body.vel).length();
    pilot.keys.set_held(Key::Forward, true);
    pilot.settle(0.1)?;
    pilot.command()?;
    let after = pilot.used.seated.and_then(|seated| seated.helm);

    // The sides, in the order of the key.
    let mut seated = seated;
    let mut sides = Vec::new();
    for _ in 0..5 {
        let HelmOrder::Keep { side, speed, .. } = seated.told(1) else {
            return Err("the second key does not keep a side".into());
        };
        sides.push(side);
        let course = Course::Keep {
            to: seated.vehicle,
            side,
            far_m: 500,
        };
        seated.helm = Some(Helm {
            course,
            speed,
            is_let_go: true,
        });
    }
    let goes_round = sides[0] == HelmSide::Left
        && sides[4] == sides[0]
        && HelmSide::ALL.iter().all(|side| sides.contains(side));
    let ends = seated.told(0) == HelmOrder::End;
    check(
        ordered.is_some() && turned < NEAR_DEG && speed > 10.0 && after.is_none(),
        format!(
            "3 s after the player looked to the side the ship flies on with {speed:.0} m/s and has turned by {turned:.2} degrees. The key for forward ended the order: {}",
            after.is_none()
        ),
    )
    .and_then(|words| match goes_round && ends {
        true => Ok(format!("{words}. The second key goes through {sides:?}")),
        false => Err(format!("the keys give the sides {sides:?}, and the first one ends the order: {ends}")),
    })
}

/// In a fast flight to a place the view turns as far as the ship turns by itself. In another
/// cell, whose axes are different, and in a flight without a goal it stays.
fn turns_along() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.command()?;
    let seated = pilot.used.seated.ok_or("the player sits in no vehicle")?;
    let cruise = |target| {
        Some(Travel::Cruise(Cruise {
            system: sim::InternId::NONE,
            at_mm: [0; 3],
            vel_mm_s: [0; 3],
            target,
        }))
    };
    let half = |yaw: f32| (f64::from(yaw) / 2.0).to_radians();
    let looks = |yaw: f32, travel| Seated {
        helm: Some(Helm {
            course: Course::Heading(DetQuat::IDENTITY),
            speed: u8::MAX,
            is_let_go: true,
        }),
        travel,
        rot: DetQuat::about([0.0, 0.0, 1.0], half(yaw).sin(), half(yaw).cos()),
        ..seated
    };
    let goal = cruise(Some(sim::InternId::of("probe:body/goal")));
    let turned = |yaw, travel| turned_on_way(&looks(10.0, travel), &looks(yaw, travel));
    let (left, far, free) = (
        turned(13.0, goal),
        turned(120.0, goal),
        turned(13.0, cruise(None)),
    );
    let is_right = left.is_some_and(|left| (left.x + 3.0).abs() < 0.01 && left.y.abs() < 0.01);
    check(
        is_right && far.is_none() && free.is_none(),
        format!(
            "a turn of 3 degrees to the left turns the view by {left:?}, another cell by {far:?}, and a flight without a goal by {free:?}"
        ),
    )
}

/// A joystick flies a whole loop and a whole roll, which the view of the mouse
/// cannot do. The camera's angles show each of the ship's directions.
fn stick() -> Result<String, String> {
    let mut pilot = Pilot::new(Drive::flying()?);
    pilot.used.by_stick = true;
    pilot.used.flight.throttle = Some(1.0);
    pilot.used.flight.turn = [0.0; 3];
    pilot.settle(2.0)?;
    let mut turned = [0.0_f32; 2];
    let mut wrong: f32 = 0.0;
    let speed = pilot.drive.body()?.body.vel[0];
    for (at, turn) in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]].into_iter().enumerate() {
        pilot.used.flight.turn = turn;
        let mut before = pilot.drive.body()?.body.rot;
        for _ in 0..8_000 / TICK_MS {
            pilot.step()?;
            let now = pilot.drive.body()?.body.rot;
            // How far the ship turned around the axis of this tick.
            let [_, y, z] = before.inverse().turn_f32(now.turn_f32(match at {
                0 => [1.0, 0.0, 0.0],
                _ => [0.0, 1.0, 0.0],
            }));
            turned[at] += if at == 0 { z.asin() } else { z.atan2(y) };
            before = now;
            let quat = Quat::from_array(now.unit().map(|part| part as f32));
            let (forward, right, up) = sim::math::angle_vectors(angles_of(quat));
            for (own, shown) in [
                ([1.0, 0.0, 0.0], forward),
                ([0.0, -1.0, 0.0], right),
                ([0.0, 0.0, 1.0], up),
            ] {
                for (own, shown) in now.turn_f32(own).into_iter().zip(shown) {
                    wrong = wrong.max((own - shown).abs());
                }
            }
        }
        pilot.used.flight.turn = [0.0; 3];
        pilot.settle(1.0)?;
    }
    let [up, right] = turned.map(f32::to_degrees);
    let view = angles_of(looking([20.0, -130.0, 0.0]));
    let same = (view[0] - 20.0).abs() < 0.01 && (view[1] + 130.0).abs() < 0.01;
    check(
        up > 360.0 && right > 360.0 && wrong < 0.01 && same && speed > 50.0,
        format!(
            "8 s with the stick pulled turned the ship up by {up:.0} degrees, and 8 s with the stick to the right rolled it by {right:.0} degrees to the right. The camera was at most {wrong:.4} off its directions"
        ),
    )
}

/// A ship far from the middle of its area stands still in the picture. The
/// camera's place next to the ship is compared with the one that 64-bit numbers
/// give, for each frame of a flight.
fn far() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    let (body, catalog) = (drive.body()?, drive.catalog());
    let vehicle = catalog.vehicle(body.class).ok_or("no such vehicle")?;
    let mut origin = crate::scene::RenderOrigin::default();
    let (mut moves, mut worst, mut plain) = (0, 0.0_f64, 0.0_f64);
    let mut home = 0;
    for frame in 0..20_000_u32 {
        // Out for the first half of the frames, and back for the second.
        let along = f64::from(frame.min(20_000 - frame)) * 11.713;
        let at = DVec3::new(along, -0.31 * along, 0.07 * along);
        let turn = frame as f32 * 0.003;
        let craft = DrawnCraft {
            class: body.class,
            at: at.as_vec3(),
            exact: at,
            rot: Quat::from_rotation_z(turn),
            vel: Vec3::X * 100.0,
            moving: catalog.moving(&body),
            aims: Vec::new(),
        };
        let chase = Chase::behind(
            vehicle,
            100.0,
            &craft,
            ([10.0, turn.to_degrees() % 360.0, 0.0], None, 1.0),
            60.0,
        );
        let stands = chase.stands(chase.at);
        let camera = crate::scene::to_bevy_exact(stands, Some(&origin));
        let drawn = crate::scene::to_bevy_exact(craft.exact, Some(&origin));
        let axes = crate::scene::game_to_bevy().inverse();
        let truth = at - stands;
        let off = |camera: Vec3, drawn: Vec3| {
            ((axes * (drawn - camera)).as_dvec3() - truth).length() * 1_000.0
        };
        worst = worst.max(off(camera, drawn));
        let plainly = |at: Vec3| crate::scene::to_bevy_world(at, None);
        plain = plain.max(off(plainly(Vec3::from_array(chase.at)), plainly(craft.at)));
        // The game moves the origin before the next frame.
        moves += u32::from(origin.follow_camera(camera).is_some());
        home = origin.origin_mm.into_iter().map(i64::abs).sum();
    }
    check(
        moves > 10 && worst < 1.0 && plain > 4.0 * worst && home == 0,
        format!(
            "on a flight of {:.0} km and back the origin moved {moves} times and returned to the middle. The ship was at most {worst:.2} mm off its place before the camera. Without this it was up to {plain:.0} mm off",
            10_000.0 * 11.713 * 1.05 / 1_000.0
        ),
    )
}

/// What the screen for a vehicle shows of a docked courier with a companion and a squad.
fn screen() -> Result<String, String> {
    let mut drive = vehicle_probes::crew_orders::at_the_station()?;
    let snapshot = drive.snapshot()?;
    let seat = seated(&snapshot, drive.catalog(), drive.player());
    let seat = seat.ok_or("the player sits in no vehicle")?;
    let around = crate::vehicle_screen::Around {
        snapshot: &snapshot,
        others: &[],
        level: drive.level(),
        resolver: None,
        trade_in: 0.5,
    };
    let of = |player: u8| crate::vehicle_screen::view(&around, sim::Seat(player), &seat);
    let (own, other) = (
        of(0).ok_or("nothing to show")?,
        of(1).ok_or("nothing to show")?,
    );
    let text = |words: &[u8]| String::from_utf8_lossy(words).into_owned();
    let seats: Vec<(String, String)> = (own.seats.iter())
        .map(|seat| (text(&seat.name), text(&seat.taken_by)))
        .collect();
    let gun = own
        .places
        .iter()
        .find(|place| text(&place.part) == "Light laser cannon");
    let gun = gun.ok_or("there is no laser cannon")?;
    let other_gun = gun
        .choices
        .iter()
        .find(|part| text(&part.name) == "Light ion cannon");
    let price = other_gun.map(|part| (part.price, part.refused.is_empty()));
    let companions: Vec<(String, bool)> = (own.companions.iter())
        .map(|one| (text(&one.name), one.seat.is_some()))
        .collect();
    let ships: Vec<String> = own.squad.iter().map(|ship| text(&ship.does)).collect();
    let needed = own
        .places
        .iter()
        .filter(|place| place.worth.is_none() && !place.part.is_empty());
    let needed: Vec<String> = needed.map(|place| text(&place.name)).collect();
    check(
        seats.first().is_some_and(|(_, who)| who == "Player 1")
            && seats.iter().filter(|(_, who)| !who.is_empty()).count() == 2
            && companions.len() == 1
            && companions[0].1
            && companions[0].0 == "Somebody"
            && other.companions.is_empty()
            && ships == ["Attacks freely"]
            && own.leads
            && own.workshop
            && own.credits == 10_000
            && gun.worth == Some(1_000)
            && price == Some((1_500, true))
            && !needed.is_empty()
            && own.places.iter().all(|place| !place.name.is_empty()),
        format!(
            "{} with the seats {seats:?}, the companions {companions:?} and a squad that {ships:?}. The gun in \"{}\" is worth {:?}, and an ion cannon costs {price:?}. The parts in {needed:?} have to stay. The player leads: {}, there is a workshop: {}, and the party has {} credits. Another player commands {} companions",
            text(&own.name),
            text(&gun.name),
            gun.worth,
            own.leads,
            own.workshop,
            own.credits,
            other.companions.len(),
        ),
    )
}

/// A pilot above Halvane Prime chooses a goal. The view begins with the star systems of the
/// records, and it finds the generated ones around the ship in the snapshot.
fn generated_goals() -> Result<String, String> {
    let (snapshot, level, place) = vehicle_probes::charts::above_halvane()?;
    let mut world = World::new();
    let presented = sim::Presented::shared(snapshot);
    world.insert_resource(PresentedSnapshot(presented, Vec::new()));
    world.insert_resource(SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: true,
        resolver: None,
    });
    let jumps = |world: &World| {
        let level = &world.resource::<SceneSwap>().level;
        let goals = crate::space_trips::choices(level, &place, None);
        let is_jump =
            |order: &TravelOrder| matches!(order, TravelOrder::Go(sim::action::Goal::Jump(_)));
        let systems = level.universe().systems().count();
        (goals.iter().filter(|order| is_jump(order)).count(), systems)
    };
    let before = jumps(&world);
    world.clear_trackers();
    let mut run = || {
        (world.run_system_cached(crate::charts::follow)).map_err(|error| error.to_string())?;
        Ok::<_, String>((jumps(&world), world.is_resource_changed::<SceneSwap>()))
    };
    let (after, begins_anew) = run()?;
    let again = run()?;
    check(
        before == (1, 2) && after.0 == 20 && after.1 > 100 && !begins_anew && again.0 == after,
        format!(
            "the pilot could jump to {} of {} systems, and with the charts of the ship to the nearest {} of {}. The views begin anew: {begins_anew}",
            before.0, before.1, after.0, after.1
        ),
    )
}

/// The pilot stands up above Halvane Prime. The room has no ship with charts in it, and its
/// windows still show the generated systems around the ship. They stay while the client does not
/// have the cell around the room.
fn stars_of_a_room() -> Result<String, String> {
    let (snapshot, level, _) = vehicle_probes::charts::above_halvane()?;
    let mut bodies = snapshot.crafts.iter().filter_map(|(_, craft)| craft.body);
    let courier = bodies.find(|body| level.inside_of(body.class).is_some());
    let courier = courier.ok_or("no ship has a room")?;
    let level = level.inside_of(courier.class).ok_or("no room")?;
    let mut nobody = (*snapshot).clone();
    nobody.crafts.clear();
    let own = OwnView {
        presented: sim::Presented::shared(Arc::new(nobody)),
        fresh: Vec::new(),
        correction: [0.0; 3],
        followed: None,
        contacts: None,
        place: None,
        others: vec![CellPicture {
            cell: sim::CellId(1),
            shown: sim::Presented::shared(snapshot),
            way: RigidXform::by_mm(courier.body.pos.to_mm().map(|mm| -mm)),
        }],
    };
    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(own.presented.clone(), Vec::new()));
    world.insert_resource(own);
    world.insert_resource(SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: true,
        resolver: None,
    });
    let mut systems = |has_ship: bool| {
        if !has_ship {
            world.resource_mut::<OwnView>().others.clear();
        }
        (world.run_system_cached(crate::charts::follow)).map_err(|error| error.to_string())?;
        let level = &world.resource::<SceneSwap>().level;
        Ok::<_, String>(level.universe().systems().count())
    };
    let (seen, kept) = (systems(true)?, systems(false)?);
    check(
        seen > 100 && kept == seen,
        format!("the room knows {seen} systems, and {kept} without the cell around it"),
    )
}

/// The probe group `vehicle keys`.
pub fn probes() -> Checks {
    vec![
        ("the bike turns to where the player looks", follows_view()),
        ("the keys for left and right turn the bike", side_keys()),
        (
            "the ship turns to where the player looks",
            ship_follows_view(),
        ),
        ("a joystick flies a loop and a roll", stick()),
        ("a ship with an order flies by itself", helm()),
        ("the view turns with a ship in a fast flight", turns_along()),
        ("a ship far away does not tremble", far()),
        ("the use key leaves on its second press", use_key()),
        (
            "the screen shows the crew, the squad and the parts",
            screen(),
        ),
        ("the pilot can jump to generated systems", generated_goals()),
        (
            "the room of a ship knows generated systems",
            stars_of_a_room(),
        ),
        ("a passenger and a character on foot do not steer", others()),
    ]
}
