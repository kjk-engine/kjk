//! Checks of ships that fly in air: the courier, which has repulsors, and a plane
//! of a mod, which has none.

use collision::{Brush, BrushWorld, Contents};
use record::parse_record_toml;
use sim_core::craft::Stat;
use sim_world::craft::{Contact, StatEffect, vehicle_buttons};
use vehicle_api::VehicleCatalog;

use super::*;

const PLANE: &str = "probe.air:vehicle/plane";

/// The speed at which the wings of the plane can just carry it.
const PLANE_STALLS_M_S: f32 = 40.0;

const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.air:vehicle/plane"
[records.fields]
name = "Plane"
mass_kg = 3000
hull = [{ at = [0.0, 0.0, 0.0], half = [4.0, 1.0, 1.0] }]
tuning = { air = "probe.air:handling/plane" }
[records.fields.seats.pilot]
kind = "pilot"
at = [1.0, 0.0, 0.5]
channels = ["flight"]

[[records]]
record = "probe.air:handling/plane"
[records.fields]
model = "atmosphere"
top_speed_m_s = 100.0
stall_speed_m_s = 40.0
accel_m_s2 = 12.0
brake_m_s2 = 10.0
coast_m_s2 = 3.0
pitch_deg_s = 60.0
yaw_deg_s = 20.0
roll_deg_s = 120.0
"#;

fn catalog() -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(RECORDS, "air.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[("probe.air".to_string(), own)])?)
}

fn plain() -> BrushWorld {
    BrushWorld::new().with(Brush::cuboid(
        [-20_000.0, -20_000.0, -2.0],
        [20_000.0, 20_000.0, 0.0],
    ))
}

/// The player in the pilot's seat of `vehicle`, which stands on level ground.
fn boarded(vehicle: &str, at: [f64; 3]) -> Result<Drive, String> {
    let mut drive = Drive::with(vehicle, at, false, (plain(), catalog()?))?;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(Command::default(), 1.0);
    Ok(drive)
}

/// The middle of a courier whose wing ends 1 m beside the player, in metres from the player's soles.
const BESIDE_WING: [f64; 3] = [-6.5, -5.6, 2.1];

/// The courier with the player in it. It hovers just over the ground.
pub(crate) fn courier() -> Result<Drive, String> {
    boarded(COURIER, BESIDE_WING)
}

fn plane() -> Result<Drive, String> {
    boarded(PLANE, [-1.0, 2.5, 1.0])
}

/// The keys for up and down, from -1 to 1.
fn rising(way: i8) -> Command {
    Command {
        up: 127 * way,
        ..Command::default()
    }
}

fn height(craft: &CraftBody) -> f32 {
    craft.body.pos.metres_f32()[2]
}

/// How far the nose is over the horizon, in degrees.
fn nose_deg(craft: &CraftBody) -> f32 {
    let nose = craft.body.rot.turn_f32([1.0, 0.0, 0.0]);
    nose[2].clamp(-1.0, 1.0).asin().to_degrees()
}

/// The angle between the nose and the way that the ship moves, in degrees.
fn slip_deg(craft: &CraftBody) -> f32 {
    let nose = craft.body.rot.turn_f32([1.0, 0.0, 0.0]);
    let along = sim_core::math::dot(craft.body.vel, nose) / length(craft.body.vel).max(0.001);
    along.clamp(-1.0, 1.0).acos().to_degrees()
}

fn takes_off() -> Result<String, String> {
    let mut drive = courier()?;
    let from = height(&drive.body()?);
    drive.run(rising(1), 5.0);
    drive.run(Command::default(), 2.0);
    let over = height(&drive.body()?);
    drive.run(Command::default(), 10.0);
    let hovers = drive.body()?;
    drive.run(rising(-1), 8.0);
    let lands = drive.body()?;
    drive.run(Command::default(), 2.0);
    let rests = drive.body()?;
    let drift = (height(&hovers) - over).abs();
    check(
        over - from > 50.0
            && drift < 0.02
            && hovers.contact == Contact::Free
            && lands.contact == Contact::Ground
            && (height(&rests) - 2.0).abs() < 0.1
            && length(rests.body.vel) < 0.01,
        format!(
            "it rises {:.1} m in 5 s, moves {:.1} mm in 10 s while it hovers, and stands on the ground with its middle at {:.2} m",
            over - from,
            drift * 1_000.0,
            height(&rests)
        ),
    )
}

fn flies_level() -> Result<String, String> {
    let mut drive = courier()?;
    drive.run(rising(1), 6.0);
    drive.run(ahead(1.0), 8.0);
    let from = drive.body()?;
    drive.run(ahead(1.0), 10.0);
    let level = drive.body()?;
    drive.run(holding(ahead(1.0), vehicle_buttons::BOOST), 8.0);
    let boost = length(drive.body()?.body.vel);
    let mut most = 0.0_f32;
    for _ in 0..4 * TICKS_A_SECOND {
        drive.step(turning(ahead(1.0), [0.0, 1.0, 0.0]), None);
        most = most.max(slip_deg(&drive.body()?));
    }
    drive.run(Command::default(), 15.0);
    let stops = drive.body()?;
    let sinks = height(&from) - height(&level);
    let speed = length(level.body.vel);
    check(
        (speed - 90.0).abs() < 0.5
            && (boost - 150.0).abs() < 1.0
            && sinks.abs() < 0.5
            && most < 40.0
            && length(stops.body.vel) < 0.02,
        format!(
            "it flies with {speed:.1} m/s and {boost:.1} m/s with boost, changes its height by {:.0} cm in 10 s, slides by {most:.0} degrees at most when it turns without a roll, and then hovers with {:.3} m/s",
            sinks.abs() * 100.0,
            length(stops.body.vel)
        ),
    )
}

fn needs_speed() -> Result<String, String> {
    let mut drive = plane()?;
    let pull = |throttle: f32| turning(ahead(throttle), [0.3, 0.0, 0.0]);
    // It is half as fast as it has to be.
    drive.run(ahead(1.0), 1.5);
    drive.run(pull(1.0), 0.5);
    let slow = drive.body()?;
    drive.run(ahead(1.0), 4.0);
    let roll = drive.body()?;
    drive.run(pull(1.0), 1.5);
    drive.run(ahead(1.0), 3.0);
    let up = drive.body()?;
    check(
        height(&slow) < 1.3 && height(&up) > 20.0 && up.contact == Contact::Free,
        format!(
            "with {:.0} m/s it stays on the ground, and with {:.0} m/s it takes off and is {:.0} m high after 4.5 s",
            length(slow.body.vel),
            length(roll.body.vel),
            height(&up)
        ),
    )
}

fn stalls() -> Result<String, String> {
    let mut drive = plane()?;
    drive.run(ahead(1.0), 8.0);
    drive.run(turning(ahead(1.0), [0.5, 0.0, 0.0]), 1.2);
    drive.run(ahead(1.0), 8.0);
    let high = drive.body()?;
    // The pilot closes the throttle and pulls the nose up, until the plane sinks
    // though its nose still points up.
    let mut stalled = None;
    for _ in 0..30 * TICKS_A_SECOND {
        drive.step(turning(Command::default(), [0.4, 0.0, 0.0]), None);
        let craft = drive.body()?;
        let slow = length(craft.body.vel) < PLANE_STALLS_M_S;
        if slow && craft.body.vel[2] < -3.0 {
            stalled = Some(craft);
            break;
        }
    }
    let stalled = stalled.ok_or("it never stalled")?;
    let (mut least, mut lowest_nose) = (f32::MAX, f32::MAX);
    for tick in 0..14 * TICKS_A_SECOND {
        // The pilot opens the throttle, and pulls once the plane is fast again.
        let craft = drive.body()?;
        let fast = length(craft.body.vel) > 1.4 * PLANE_STALLS_M_S;
        let pull = if fast && nose_deg(&craft) < 5.0 {
            0.6
        } else {
            0.0
        };
        drive.step(turning(ahead(1.0), [pull, 0.0, 0.0]), None);
        lowest_nose = lowest_nose.min(nose_deg(&craft));
        if tick > TICKS_A_SECOND {
            least = least.min(height(&craft));
        }
    }
    let flies = drive.body()?;
    check(
        lowest_nose < -20.0
            && least > 5.0
            && length(flies.body.vel) > PLANE_STALLS_M_S
            && flies.body.vel[2] > -1.0,
        format!(
            "at {:.0} m it sinks with {:.0} m/s though its nose is {:.0} degrees up, its nose falls to {:.0} degrees, and at {:.0} m it flies again with {:.0} m/s (it was {:.0} m high before)",
            height(&stalled),
            -stalled.body.vel[2],
            nose_deg(&stalled),
            lowest_nose,
            least,
            length(flies.body.vel),
            height(&high)
        ),
    )
}

fn wreck_falls() -> Result<String, String> {
    let mut drive = Drive::on_foot(plain(), catalog()?, false)?;
    let catalog = Arc::clone(drive.level.vehicles());
    let def = (catalog.vehicle(InternId::of(COURIER))).ok_or("there is no courier")?;
    let mut parts = 0;
    let mut fell = Vec::new();
    for (is_wreck, y) in [(false, 0.0), (true, 100.0)] {
        let at = CraftPos::from_metres([30.0, y, 60.0]).ok_or("out of reach")?;
        let body = RigidState::at(at, DetQuat::IDENTITY);
        let mut craft = catalog.new_craft(def, body, Medium::Air, || {
            parts += 1;
            PartInstanceId(parts)
        });
        if is_wreck {
            craft.systems.as_mut().ok_or("no systems")?.hull = 0;
        }
        drive.craft = (drive.universe.spawn_craft_in_cell(CELL, &craft)).ok_or("no number")?;
        drive.run(Command::default(), 12.0);
        fell.push(drive.body()?);
    }
    check(
        (height(&fell[0]) - 60.0).abs() < 0.1
            && height(&fell[1]) < 2.2
            && length(fell[1].body.vel) < 0.1,
        format!(
            "without a pilot the ship hovers at {:.1} m, and with a destroyed hull it falls and lies on the ground with its middle at {:.1} m",
            height(&fell[0]),
            height(&fell[1])
        ),
    )
}

/// A mod takes the whole top speed of a courier away in fast flight. The ship cannot speed up
/// again, but it glides on and gets slower little by little.
fn glides() -> Result<String, String> {
    let mut drive = courier()?;
    drive.run(rising(1), 6.0);
    drive.run(ahead(1.0), 12.0);
    let before = length(drive.body()?.body.vel);
    let craft = drive.craft;
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(craft, |craft| {
        if let Some(systems) = &mut craft.systems {
            systems.tune(StatEffect {
                of: InternId::of("probe.air"),
                key: 1,
                stat: Stat::TopSpeed,
                by: -1_000,
                until_ms: u64::MAX,
            });
        }
    });
    drive.run(ahead(1.0), 0.5);
    let top = drive.state()?.stats.ok_or("no numbers")?.top_speed;
    let after = length(drive.body()?.body.vel);
    drive.run(ahead(1.0), 3.0);
    let later = length(drive.body()?.body.vel);
    check(
        top == 0.0 && after > 0.8 * before && later < after,
        format!(
            "it flew {before:.1} m/s. With a top speed of {top:.1} m/s it still flew {after:.1} m/s after half a second and {later:.1} m/s 3 s later"
        ),
    )
}

/// How far ahead of the player the ground ends on which characters can walk.
const EDGE_M: f32 = 60.0;

/// The invisible wall at the end of the ground stops a bike. A ship flies through it.
fn passes_edge() -> Result<String, String> {
    let level = || {
        let mut wall = Brush::cuboid([EDGE_M, -1_000.0, -2.0], [EDGE_M + 0.1, 1_000.0, 100.0]);
        wall.contents = Contents::WALK_CLIP;
        plain().with(wall)
    };
    let mut bike = Drive::with(BIKE, [1.0, 1.0, 1.0], false, (level(), catalog()?))?;
    bike.enter(0);
    bike.seated(0)?;
    bike.run(ahead(1.0), 8.0);
    let stops = bike.body()?.body.pos.metres_f32()[0];
    let mut ship = Drive::with(COURIER, BESIDE_WING, false, (level(), catalog()?))?;
    ship.enter(0);
    ship.seated(0)?;
    ship.run(rising(1), 1.0);
    ship.run(ahead(1.0), 8.0);
    let passes = ship.body()?.body.pos.metres_f32()[0];
    check(
        stops < EDGE_M && stops > EDGE_M - 5.0 && passes > EDGE_M + 100.0,
        format!(
            "with the wall at {EDGE_M} m the bike stops at {stops:.1} m, and the ship is at {passes:.0} m"
        ),
    )
}

/// The probe group `ships in air`.
pub fn probes() -> Checks {
    vec![
        ("a ship takes off, hovers and lands", takes_off()),
        ("a ship flies level in air", flies_level()),
        ("a plane needs speed to take off", needs_speed()),
        ("a plane that is too slow stalls", stalls()),
        ("a wreck falls down", wreck_falls()),
        ("a ship without a top speed glides on", glides()),
        ("a ship leaves the ground for walking", passes_edge()),
        (
            "a ship handles the same in air with long ticks",
            any_tick(COURIER, Medium::Air),
        ),
        (
            "a plane handles the same with long ticks",
            catalog().and_then(|catalog| any_tick_of(&catalog, PLANE, Medium::Air)),
        ),
    ]
}
