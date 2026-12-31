//! Checks of vehicles that drive on wheels, walk on legs or follow a path. All of
//! them come from the records of a mod.

use collision::{Brush, BrushWorld};
use record::parse_record_toml;
use sim::Command;
use sim::probe::{Checks, check};
use sim_core::universe::{CellFrame, GravityField, PortalSpec, frame_xform};
use sim_core::{CellId, InternId, Medium};
use sim_world::craft::{Contact, CraftBody, RigidState, vehicle_buttons};
use vehicle_api::{MountDef, VehicleCatalog};
use vehicle_handling::{rail, walker, wheeled};

use crate::travel::catalogs_with;
use crate::{
    CELL, Drive, TICKS_A_SECOND, ahead, any_tick_of, checked, heading, holding, length, level_on,
    turning,
};

pub(crate) const ROVER: &str = "probe.wheels:vehicle/rover";
pub(crate) const TANK: &str = "probe.wheels:vehicle/tank";
pub(crate) const MOTORCYCLE: &str = "probe.wheels:vehicle/motorcycle";
pub(crate) const WALKER: &str = "probe.wheels:vehicle/walker";
const TRAIN: &str = "probe.wheels:vehicle/train";
const RACER: &str = "probe.wheels:vehicle/racer";

/// How far the middle of the rover is over level ground, in metres.
const ROVER_HEIGHT_M: f32 = 1.0;

/// The mod with the vehicles.
const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.wheels:vehicle/rover"
[records.fields]
name = "Rover"
mass_kg = 1400
hull = [{ at = [0.0, 0.0, 0.2], half = [1.9, 0.9, 0.6] }]
tuning = { air = "probe.wheels:handling/rover" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.3, 0.4, 0.3]
channels = ["flight"]
[records.fields.wheels]
front_left = { at = [1.4, 1.0, -0.5], radius_m = 0.5, steers = true }
front_right = { at = [1.4, -1.0, -0.5], radius_m = 0.5, steers = true }
rear_left = { at = [-1.4, 1.0, -0.5], radius_m = 0.5 }
rear_right = { at = [-1.4, -1.0, -0.5], radius_m = 0.5 }

[[records]]
record = "probe.wheels:handling/rover"
[records.fields]
model = "wheeled"
top_speed_m_s = 25.0
boost_speed_m_s = 35.0
accel_m_s2 = 7.0
turn_deg_s = 80.0
turn_radius_m = 6.0

[[records]]
record = "probe.wheels:vehicle/tank"
[records.fields]
name = "Tank"
mass_kg = 20000
hull = [{ at = [0.0, 0.0, 0.3], half = [3.0, 1.5, 0.8] }]
tuning = { air = "probe.wheels:handling/tank" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.3, 0.4, 0.3]
channels = ["flight"]
[records.fields.wheels]
left_1 = { at = [2.4, 1.6, -0.7], radius_m = 0.4 }
left_2 = { at = [0.8, 1.6, -0.7], radius_m = 0.4 }
left_3 = { at = [-0.8, 1.6, -0.7], radius_m = 0.4 }
left_4 = { at = [-2.4, 1.6, -0.7], radius_m = 0.4 }
right_1 = { at = [2.4, -1.6, -0.7], radius_m = 0.4 }
right_2 = { at = [0.8, -1.6, -0.7], radius_m = 0.4 }
right_3 = { at = [-0.8, -1.6, -0.7], radius_m = 0.4 }
right_4 = { at = [-2.4, -1.6, -0.7], radius_m = 0.4 }

[[records]]
record = "probe.wheels:handling/tank"
[records.fields]
model = "wheeled"
steering = "tracks"
top_speed_m_s = 14.0
accel_m_s2 = 4.0
turn_deg_s = 45.0

[[records]]
record = "probe.wheels:vehicle/motorcycle"
[records.fields]
name = "Motorcycle"
mass_kg = 250
hull = [{ at = [0.0, 0.0, 0.1], half = [1.0, 0.25, 0.4] }]
tuning = { air = "probe.wheels:handling/motorcycle" }
[records.fields.seats.pilot]
kind = "pilot"
at = [-0.2, 0.0, 0.4]
channels = ["flight"]
[records.fields.wheels]
front = { at = [0.8, 0.0, -0.3], radius_m = 0.35, steers = true, drives = false }
rear = { at = [-0.8, 0.0, -0.3], radius_m = 0.35 }

[[records]]
record = "probe.wheels:handling/motorcycle"
[records.fields]
model = "wheeled"
top_speed_m_s = 40.0
accel_m_s2 = 9.0
turn_deg_s = 90.0
turn_radius_m = 4.0

[[records]]
record = "probe.wheels:vehicle/walker"
[records.fields]
name = "Walker"
mass_kg = 9000
hull = [{ at = [0.0, 0.0, 0.5], half = [1.6, 1.4, 1.2] }]
tuning = { air = "probe.wheels:handling/walker" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.3, 0.4, 0.3]
channels = ["flight"]
exits = [[0.0, 2.5, -4.0]]

[[records]]
record = "probe.wheels:handling/walker"
[records.fields]
model = "walker"
height_m = 4.0
stride_m = 5.0
top_speed_m_s = 6.0
accel_m_s2 = 4.0
turn_deg_s = 40.0

[[records]]
record = "probe.wheels:path/round"
[records.fields]
closed = true
points = [
    [60.0, 0.0, 1.0], [42.426, 42.426, 1.0], [0.0, 60.0, 1.0], [-42.426, 42.426, 1.0],
    [-60.0, 0.0, 1.0], [-42.426, -42.426, 1.0], [0.0, -60.0, 1.0], [42.426, -42.426, 1.0],
]

[[records]]
record = "probe.wheels:path/track"
[records.fields]
points = [[0.0, 0.0, 0.5], [100.0, 0.0, 0.5], [200.0, 40.0, 0.5]]

[[records]]
record = "probe.wheels:vehicle/train"
[records.fields]
name = "Train"
mass_kg = 40000
hull = [{ at = [0.0, 0.0, 0.0], half = [6.0, 1.4, 1.4] }]
tuning = { air = "probe.wheels:handling/train" }
path = "probe.wheels:path/round"

[[records]]
record = "probe.wheels:handling/train"
[records.fields]
model = "rail"
driver = "itself"
top_speed_m_s = 20.0
accel_m_s2 = 2.0
height_m = 1.5

[[records]]
record = "probe.wheels:vehicle/racer"
[records.fields]
name = "Racer"
mass_kg = 300
hull = [{ at = [0.0, 0.0, 0.0], half = [1.5, 0.4, 0.4] }]
tuning = { air = "probe.wheels:handling/racer" }
path = "probe.wheels:path/track"
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.3]
channels = ["flight"]

[[records]]
record = "probe.wheels:handling/racer"
[records.fields]
model = "rail"
top_speed_m_s = 60.0
accel_m_s2 = 20.0
height_m = 0.8
half_width_m = 6.0
side_speed_m_s = 8.0
bank = 0.5
"#;

/// The vehicles of kjk and of the mod, with `more` records on top.
pub(crate) fn catalog(more: &str) -> Result<VehicleCatalog, String> {
    let mut patches = Vec::new();
    for (name, text) in [("probe.wheels", RECORDS), ("probe.more", more)] {
        if !text.is_empty() {
            let own = parse_record_toml(text, "wheels.rec.toml")?;
            patches.push((name.to_string(), own));
        }
    }
    checked(&vehicle_builtin::records()?.with(&patches)?)
}

/// Level ground, `brushes` on it, and `vehicle` in the air beside the player.
fn driving(vehicle: &str, brushes: Vec<Brush>, height: f64) -> Result<Drive, String> {
    let mut world = BrushWorld::new().with(Brush::cuboid(
        [-1_000.0, -1_000.0, -2.0],
        [1_000.0, 1_000.0, 0.0],
    ));
    world.brushes.extend(brushes);
    let at = [0.0, 3.0, height];
    let mut drive = Drive::with(vehicle, at, false, (world, catalog("")?))?;
    drive.run(Command::default(), 2.0);
    if drive.state()?.seats.is_some() {
        drive.enter(0);
        drive.seated(0)?;
    }
    Ok(drive)
}

/// The player in `vehicle`, which starts `height` metres up, 20 m in front of a ramp
/// that rises 1 m in 4 m.
pub(crate) fn uphill(vehicle: &str, height: f64) -> Result<Drive, String> {
    let ramp = Brush::ramp([20.0, -20.0, 0.0], [80.0, 20.0, 15.0], 0, false);
    driving(vehicle, vec![ramp], height)
}

/// The racer on its track, with the player in the pilot's seat.
pub fn racing() -> Result<Drive, String> {
    driving(RACER, Vec::new(), 1.3)
}

/// How far the nose is above the horizon, in degrees.
fn pitch(body: &RigidState) -> f32 {
    let [_, _, z] = body.rot.turn_f32([1.0, 0.0, 0.0]);
    z.asin().to_degrees()
}

/// How far the left side is above the right side, in degrees.
fn roll(body: &RigidState) -> f32 {
    let [_, _, z] = body.rot.turn_f32([0.0, 1.0, 0.0]);
    z.asin().to_degrees()
}

fn place(craft: &CraftBody) -> [f32; 3] {
    craft.body.pos.metres_f32()
}

fn stands() -> Result<String, String> {
    let mut drive = driving(ROVER, Vec::new(), 1.6)?;
    let craft = drive.body()?;
    let wheels: Vec<f32> = (0..4).map(|nth| wheeled::wheel_up(&craft, nth)).collect();
    let far = wheels.iter().fold(0.0_f32, |far, up| far.max(up.abs()));
    let height = place(&craft)[2];
    check(
        (height - ROVER_HEIGHT_M).abs() < 0.02
            && far < 0.05
            && pitch(&craft.body).abs() < 0.2
            && length(craft.body.vel) < 0.02,
        format!(
            "it was dropped from 60 cm and stands {height:.3} m high on its wheels, which are at {wheels:.2?} of their travel"
        ),
    )
}

fn drives() -> Result<String, String> {
    let mut drive = driving(ROVER, Vec::new(), 1.0)?;
    drive.run(ahead(1.0), 6.0);
    let full = length(drive.body()?.body.vel);
    drive.run(holding(ahead(1.0), vehicle_buttons::BOOST), 4.0);
    let boost = length(drive.body()?.body.vel);
    let from = place(&drive.body()?);
    drive.run(holding(Command::default(), vehicle_buttons::BRAKE), 5.0);
    let craft = drive.body()?;
    let way = place(&craft)[0] - from[0];
    check(
        (full - 25.0).abs() < 0.2
            && (boost - 35.0).abs() < 0.3
            && length(craft.body.vel) < 0.02
            && (way - 51.0).abs() < 3.0,
        format!("{full:.1} m/s, {boost:.1} m/s with boost, and the brake stops it in {way:.1} m"),
    )
}

fn turns() -> Result<String, String> {
    // The rover cannot turn while it stands. A tank can.
    let mut spots = Vec::new();
    for vehicle in [ROVER, TANK] {
        let mut drive = driving(vehicle, Vec::new(), 1.2)?;
        let from = heading(&drive.body()?.body);
        drive.run(turning(Command::default(), [0.0, 1.0, 0.0]), 2.0);
        spots.push(heading(&drive.body()?.body) - from);
    }
    // At a low speed it drives the circle of its record.
    let mut drive = driving(ROVER, Vec::new(), 1.0)?;
    let slow = turning(ahead(0.2), [0.0, 1.0, 0.0]);
    drive.run(slow, 4.0);
    let mut wide = (f32::MAX, f32::MIN);
    for _ in 0..10 * TICKS_A_SECOND {
        drive.step(slow, None);
        let [_, y, _] = place(&drive.body()?);
        wide = (wide.0.min(y), wide.1.max(y));
    }
    let circle = wide.1 - wide.0;
    check(
        spots[0].abs() < 0.5 && spots[1] > 75.0 && (circle - 12.0).abs() < 0.6,
        format!(
            "on the spot the rover turns {:.1} degrees and the tank {:.1}, and the rover's smallest circle is {circle:.1} m wide",
            spots[0], spots[1]
        ),
    )
}

fn at_speed() -> Result<String, String> {
    let mut drive = driving(ROVER, Vec::new(), 1.0)?;
    drive.run(ahead(1.0), 6.0);
    let hard = turning(ahead(1.0), [0.0, 1.0, 0.0]);
    let (mut slid, mut most, mut leaned) = (0.0_f32, 0.0_f32, 0.0_f32);
    for _ in 0..4 * TICKS_A_SECOND {
        drive.step(hard, None);
        let body = drive.body()?.body;
        let left = body.rot.turn_f32([0.0, 1.0, 0.0]);
        let aside: f32 = (0..3).map(|axis| left[axis] * body.vel[axis]).sum();
        slid = slid.max(aside.abs());
        most = most.max(body.spin[2].abs() * length(body.vel));
        leaned = leaned.max(roll(&body).abs());
    }
    check(
        slid < 0.5 && most < 9.0 && most > 7.0 && leaned > 0.5 && leaned < 12.0,
        format!(
            "at 25 m/s a turn pulls with {most:.1} m/s², the body leans {leaned:.1} degrees, and it slides to the side with {slid:.2} m/s at most"
        ),
    )
}

/// A ramp of `degrees` from 20 m in front of the player, `long` metres long.
fn ramp(degrees: f32, long: f32) -> Brush {
    let rise = long * degrees.to_radians().tan();
    Brush::ramp([20.0, -20.0, 0.0], [20.0 + long, 20.0, rise], 0, false)
}

fn climbs() -> Result<String, String> {
    let mut drive = driving(ROVER, vec![ramp(20.0, 60.0)], 1.0)?;
    drive.run(ahead(0.5), 5.0);
    let up = drive.body()?;
    drive.run(Command::default(), 3.0);
    let parked = drive.body()?;
    drive.run(Command::default(), 5.0);
    let later = drive.body()?;
    let way: [f32; 3] = std::array::from_fn(|axis| place(&later)[axis] - place(&parked)[axis]);
    check(
        (pitch(&up.body) - 20.0).abs() < 2.0
            && place(&up)[2] > 4.0
            && length(way) < 0.05
            && (pitch(&later.body) - 20.0).abs() < 1.5,
        format!(
            "its nose points up by {:.1} degrees on a ramp of 20 degrees, and in 5 s without a driver's foot it rolls {:.3} m",
            pitch(&up.body),
            length(way)
        ),
    )
}

fn curb() -> Result<String, String> {
    let step = Brush::cuboid([15.0, -20.0, 0.0], [60.0, 20.0, 0.25]);
    let mut drive = driving(ROVER, vec![step], 1.0)?;
    let mut leaned = 0.0_f32;
    for _ in 0..5 * TICKS_A_SECOND {
        drive.step(ahead(0.3), None);
        leaned = leaned.max(pitch(&drive.body()?.body).abs());
    }
    let craft = drive.body()?;
    let [x, _, z] = place(&craft);
    check(
        x > 20.0 && (z - ROVER_HEIGHT_M - 0.25).abs() < 0.03 && leaned > 2.0 && leaned < 15.0,
        format!(
            "it is {z:.2} m high after a step of 25 cm, and its nose moved by {leaned:.1} degrees at most"
        ),
    )
}

fn jumps() -> Result<String, String> {
    let mut drive = driving(ROVER, vec![ramp(15.0, 12.0)], 1.0)?;
    let (mut air, mut leaned) = (0, 0.0_f32);
    for _ in 0..6 * TICKS_A_SECOND {
        drive.step(ahead(0.8), None);
        let craft = drive.body()?;
        air += u64::from((0..4).all(|nth| wheeled::wheel_up(&craft, nth) <= -1.0));
        leaned = leaned.max(roll(&craft.body).abs());
    }
    drive.run(Command::default(), 2.0);
    let craft = drive.body()?;
    let seconds = air as f32 / TICKS_A_SECOND as f32;
    check(
        seconds > 0.4
            && (place(&craft)[2] - ROVER_HEIGHT_M).abs() < 0.05
            && pitch(&craft.body).abs() < 1.0
            && leaned < 5.0,
        format!(
            "it is in the air for {seconds:.1} s after a ramp and then stands {:.2} m high",
            place(&craft)[2]
        ),
    )
}

fn leans() -> Result<String, String> {
    let mut drive = driving(MOTORCYCLE, Vec::new(), 0.8)?;
    let still = roll(&drive.body()?.body);
    drive.run(ahead(0.5), 5.0);
    let straight = roll(&drive.body()?.body);
    drive.run(turning(ahead(0.5), [0.0, 1.0, 0.0]), 2.0);
    let craft = drive.body()?;
    let turning = roll(&craft.body);
    check(
        still.abs() < 0.5 && straight.abs() < 0.5 && turning < -18.0 && turning > -30.0,
        format!(
            "it stands upright, and in a left turn at {:.0} m/s it leans {:.0} degrees to the left",
            length(craft.body.vel),
            -turning
        ),
    )
}

fn walks() -> Result<String, String> {
    let mut drive = driving(WALKER, Vec::new(), 4.0)?;
    drive.run(ahead(1.0), 3.0);
    let (mut strides, mut before) = (0.0_f32, walker::stride(&drive.body()?));
    let from = place(&drive.body()?)[0];
    let (mut slow, mut fast) = (f32::MAX, 0.0_f32);
    for _ in 0..10 * TICKS_A_SECOND {
        drive.step(ahead(1.0), None);
        let craft = drive.body()?;
        let now = walker::stride(&craft);
        strides += (now - before).rem_euclid(1.0);
        before = now;
        let speed = length(craft.body.vel);
        (slow, fast) = (slow.min(speed), fast.max(speed));
    }
    let way = place(&drive.body()?)[0] - from;
    let (stride, mean) = (way / strides, way / 10.0);
    // It ends its step before it stands.
    let mut down = Vec::new();
    for more in 0..6 {
        drive.run(ahead(1.0), 1.0 + 0.13 * more as f32);
        drive.run(Command::default(), 4.0);
        let craft = drive.body()?;
        let foot = walker::stride(&craft) * 2.0;
        down.push((foot - foot.round()).abs() < 0.06 && length(craft.body.vel) < 0.01);
    }
    let height = place(&drive.body()?)[2];
    check(
        (stride - 5.0).abs() < 0.05
            && (mean - 6.0).abs() < 0.1
            && slow < 5.2
            && fast > 6.5
            && down.iter().all(|down| *down)
            && (height - 4.0).abs() < 0.05,
        format!(
            "two steps bring it {stride:.2} m ahead, it goes {mean:.2} m/s with {slow:.1} to {fast:.1} m/s within a step, and it always stops with both feet down"
        ),
    )
}

fn walks_uphill() -> Result<String, String> {
    let mut heights = Vec::new();
    for degrees in [30.0, 55.0] {
        let mut drive = driving(WALKER, vec![ramp(degrees, 40.0)], 4.0)?;
        drive.run(ahead(1.0), 7.0);
        heights.push(place(&drive.body()?)[2] - 4.0);
    }
    check(
        heights[0] > 8.0 && heights[1] < 6.0,
        format!(
            "after 7 s it is {:.1} m up on a slope of 30 degrees and {:.1} m up on one of 55 degrees",
            heights[0], heights[1]
        ),
    )
}

fn train() -> Result<String, String> {
    let mut drive = driving(TRAIN, Vec::new(), 2.0)?;
    drive.run(Command::default(), 15.0);
    let (mut off, mut turned, mut before) = (0.0_f32, 0.0, heading(&drive.body()?.body));
    let long = drive.path(TRAIN)?.long();
    let start = rail::along(&drive.body()?);
    let mut came = 0.0_f64;
    let mut last = start;
    for _ in 0..20 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        let craft = drive.body()?;
        let [x, y, z] = place(&craft);
        off = off.max((x.hypot(y) - 60.0).abs()).max((z - 2.5).abs());
        let now = heading(&craft.body);
        turned += (now - before + 540.0).rem_euclid(360.0) - 180.0;
        before = now;
        let along = rail::along(&craft);
        came += (along - last).rem_euclid(long);
        last = along;
    }
    let speed = length(drive.body()?.body.vel);
    // 400 m on a circle with a radius of 60 m are 382 degrees.
    check(
        off < 0.6 && (turned - 382.0).abs() < 6.0 && (speed - 20.0).abs() < 0.3,
        format!(
            "it goes by itself with {speed:.1} m/s, turned {turned:.0} degrees on {came:.0} m of rails, and was {off:.2} m off the circle at most"
        ),
    )
}

/// The area behind the doorways of the railway.
const BEYOND: CellId = CellId(9);
/// Where the middle of that area is in the first one, in metres. The area is turned by a quarter
/// to the left.
const BEYOND_AT: [f32; 2] = [100.0, 30.0];

/// A place of the first area in metres, as the area `BEYOND` has it.
fn beyond([x, y, z]: [f32; 3]) -> [f32; 3] {
    [y - BEYOND_AT[1], BEYOND_AT[0] - x, z]
}

/// A doorway where the rails go through Y = 0 at `x`. The part of the area with Y over 0 is in
/// `BEYOND`.
fn gate(id: u32, x: f32) -> PortalSpec {
    let units = |at: [f32; 3]| at.map(|metres| metres / collision::UNIT);
    let (low, high) = ([x - 5.0, -1.5, -1.0], [x + 5.0, -0.1, 6.0]);
    let [from, to] = [[low[0], 0.1, low[2]], [high[0], 1.5, high[2]]];
    let [back, forth] = [beyond(low), beyond(high)];
    PortalSpec {
        id,
        cell_a: CELL,
        cell_b: BEYOND,
        a_to_b_min_units: units(from),
        a_to_b_max_units: units(to),
        b_to_a_min_units: units(std::array::from_fn(|axis| back[axis].min(forth[axis]))),
        b_to_a_max_units: units(std::array::from_fn(|axis| back[axis].max(forth[axis]))),
        band_half_depth_units: 100.0,
        open: true,
    }
}

/// The rails lead through a doorway into the next area and through another one back. The train
/// follows them through both, although the next area is turned.
fn through_doorways() -> Result<String, String> {
    let mut drive = Drive::with(
        TRAIN,
        [58.0, -20.0, 2.0],
        false,
        (crate::ground(), catalog("")?),
    )?;
    let mut frame = CellFrame::at_mm(BEYOND, [100_000, 30_000, 0]);
    frame.rot = MountDef::facing(90.0);
    let level = level_on(crate::ground(), catalog("")?)?;
    let config = sim::WorldConfig::one_seat();
    drive.universe.activate_cell(BEYOND, frame, level, config)?;
    for (id, x) in [(1, 60.0), (2, -60.0)] {
        let added = drive.universe.add_portal(gate(id, x));
        added.map_err(|broken| broken.to_string())?;
    }
    drive.run(Command::default(), 0.1);
    let (mut homes, mut off, mut jump) = (vec![CELL], 0.0_f32, 0.0_f32);
    let mut last: Option<[f32; 3]> = None;
    for _ in 0..45 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        let home = (drive.universe.entity_cell(drive.craft)).ok_or("the train is gone")?;
        let way = frame_xform(drive.universe.frames(), home, CELL).ok_or("no way back")?;
        let at = way.apply_metres(place(&drive.body()?));
        off = off.max((at[0].hypot(at[1]) - 60.0).abs());
        if let Some(last) = last {
            jump = jump.max(length(std::array::from_fn(|axis| at[axis] - last[axis])));
        }
        last = Some(at);
        if homes.last() != Some(&home) {
            homes.push(home);
        }
    }
    let speed = length(drive.body()?.body.vel);
    // It goes twice around in this time, and it goes 16 cm in a tick.
    check(
        homes.starts_with(&[CELL, BEYOND, CELL, BEYOND])
            && off < 0.6
            && jump < 0.2
            && (speed - 20.0).abs() < 0.3,
        format!(
            "it was in the areas {:?} by turns, {off:.2} m off the circle at most, and went {:.0} cm in a tick at most. It has {speed:.1} m/s",
            homes.iter().map(|home| home.0).collect::<Vec<_>>(),
            100.0 * jump
        ),
    )
}

fn races() -> Result<String, String> {
    let mut drive = driving(RACER, Vec::new(), 1.3)?;
    let mut sides = Vec::new();
    let mut off = 0.0_f32;
    for way in [1.0, -1.0] {
        for _ in 0..2 * TICKS_A_SECOND {
            drive.step(turning(ahead(0.5), [0.0, way, 0.0]), None);
            let craft = drive.body()?;
            let on = drive.path(RACER)?.at(rail::along(&craft));
            let [x, y, z] = place(&craft);
            let far = [x - on.at[0], y - on.at[1], z - on.at[2] - 0.8];
            off = off.max((length(far) - rail::aside(&craft).abs()).abs());
        }
        sides.push(rail::aside(&drive.body()?));
    }
    drive.run(ahead(1.0), 8.0);
    let craft = drive.body()?;
    let (end, long) = (rail::along(&craft), drive.path(RACER)?.long());
    check(
        sides == [6.0, -6.0] && off < 0.05 && end == long && length(craft.body.vel) < 0.01,
        format!(
            "it goes to {:.1} m to the left and to {:.1} m to the right of the path, and it stops at the path's end after {end:.0} m",
            sides[0], -sides[1]
        ),
    )
}

fn refused() -> Result<String, String> {
    let wrong = |fields: &str, says: &str| {
        let text = format!("schema = 1\n[[records]]\n{fields}");
        match catalog(&text) {
            Ok(_) => Err(format!("a record is good that should not be: {fields}")),
            Err(error) if error.contains(says) => Ok(()),
            Err(error) => Err(format!("`{says}` is not in the message `{error}`")),
        }
    };
    let bike = "record = \"kjk.vehicles:vehicle/speeder_bike\"\n[records.fields]\n";
    let rover = "record = \"probe.wheels:vehicle/rover\"\n[records.fields";
    wrong(
        &format!("{bike}tuning = {{ air = \"probe.wheels:handling/rover\" }}"),
        "needs a vehicle with wheels",
    )?;
    wrong(
        &format!("{bike}tuning = {{ air = \"probe.wheels:handling/train\" }}"),
        "needs a vehicle with a path",
    )?;
    wrong(
        &format!(
            "{rover}.wheels.rear_left]\nat = [1.0, 1.0, -0.5]\n[records.fields.wheels.rear_right]\nat = [1.0, -1.0, -0.5]"
        ),
        "its middle is not between its wheels",
    )?;
    wrong(
        &format!("{rover}]\npath = \"probe.wheels:path/nowhere\""),
        "there is no path record",
    )?;
    wrong(
        "record = \"probe.wheels:path/track\"\n[records.fields]\npoints = [[0.0, 0.0, 0.0]]",
        "it needs at least 2",
    )?;
    Ok("5 wrong records are refused, each with its reason".into())
}

/// A place can be so far away that its distance is no number any more. The records of a path and of
/// a vehicle with wheels are refused then.
fn out_of_reach() -> Result<String, String> {
    let is_refused = |fields: &str, says: &str| {
        let text = format!("schema = 1\n[[records]]\n{fields}");
        catalog(&text).is_err_and(|error| error.contains(says))
    };
    let path = is_refused(
        "record = \"probe.wheels:path/track\"\n[records.fields]\npoints = [[0.0, 0.0, 0.0], [1e30, 0.0, 0.0]]",
        "too far away",
    );
    let wheel = is_refused(
        "record = \"probe.wheels:vehicle/rover\"\n[records.fields.wheels.rear_left]\nat = [1e30, 1.0, -0.5]",
        "its middle is not between its wheels",
    );
    check(
        path && wheel,
        format!(
            "a path with a place that nothing can reach is refused: {path}. A rover with such a wheel is refused: {wheel}"
        ),
    )
}

fn steady(vehicle: &str) -> Result<String, String> {
    let catalog = catalog("")?;
    if catalog.vehicle(InternId::of(vehicle)).is_none() {
        return Err("there is no such vehicle".into());
    }
    any_tick_of(&catalog, vehicle, Medium::Air)
}

/// A walker stands on the ground of a moon without air. In open space nothing carries it.
fn stands_without_air() -> Result<String, String> {
    const MOON: &str = r#"
schema = 1
[[records]]
record = "probe.wheels:vehicle/walker"
[records.fields.tuning]
vacuum = "probe.wheels:handling/walker"
"#;
    let mut found = Vec::new();
    for gravity in [
        GravityField::Uniform { thousandths: 166 },
        GravityField::ZeroG,
    ] {
        let mut frame = CellFrame::root(CELL);
        (frame.medium, frame.gravity) = (Medium::Vacuum, gravity);
        let level = level_on(crate::ground(), catalog(MOON)?)?;
        let mut drive = Drive::in_frame(level, frame, 1)?.parked(WALKER, [0.0, 6.0, 4.0], true)?;
        drive.run(Command::default(), 3.0);
        let craft = drive.body()?;
        found.push((craft.contact, place(&craft)[2]));
    }
    let [moon, space] = [found[0], found[1]];
    check(
        moon.0 == Contact::Ground && (moon.1 - 4.0).abs() < 0.2 && space.0 == Contact::Free,
        format!("on the moon it is {moon:?}, and in open space {space:?}"),
    )
}

/// The sample mod `desert-machines`: its droid walks in whole steps while a character steers it from
/// a distance. The driver of its tram gets on from the sand 5 m away, and the tram goes around on its
/// track.
fn sample() -> Result<String, String> {
    const DROID: &str = "desert-machines:vehicle/spider_droid";
    const TRAM: &str = "desert-machines:vehicle/tram";
    const FILES: [(&str, &str); 2] = [
        (
            "walker.rec.toml",
            include_str!("../../../samples/mods/desert-machines/records/walker.rec.toml"),
        ),
        (
            "tram.rec.toml",
            include_str!("../../../samples/mods/desert-machines/records/tram.rec.toml"),
        ),
    ];
    let vehicles = || Ok::<_, String>(catalogs_with("desert-machines", &FILES)?.0);
    let mut drive = Drive::with(
        DROID,
        [3.0, 0.0, 1.3],
        false,
        (crate::ground(), vehicles()?),
    )?;
    drive.run(Command::default(), 1.0);
    drive.enter(0);
    // The player stays on foot and has the droid from there.
    let from = place(&drive.body()?)[0];
    let (mut strides, mut before) = (0.0_f32, walker::stride(&drive.body()?));
    for _ in 0..5 * TICKS_A_SECOND {
        drive.step(ahead(1.0), None);
        let now = walker::stride(&drive.body()?);
        strides += (now - before).rem_euclid(1.0);
        before = now;
    }
    let droid = place(&drive.body()?);
    let stride = (droid[0] - from) / strides;

    // The track is high over the ground of this check. The driver gets on from 5 m beside the tram,
    // where the sand of the Dune Sea is 1.6 m below the middle of the tram.
    let start = [274.0, 224.0, 91.8];
    let mut drive = Drive::with(TRAM, start, false, (crate::ground(), vehicles()?))?;
    drive.run(Command::default(), 1.0);
    let [x, y, z] = place(&drive.body()?);
    crate::rooms::put_player(&mut drive, [x + 5.0, y, z - 1.6])?;
    drive.enter(0);
    drive.seated(0)?;
    let (mut off, mut turned, mut before) = (0.0_f32, 0.0_f32, None::<f32>);
    for _ in 0..30 * TICKS_A_SECOND {
        drive.step(ahead(1.0), None);
        let at = place(&drive.body()?);
        let out = [at[0] - 229.0, at[1] - 224.0];
        off = off.max((out[0].hypot(out[1]) - 45.0).abs());
        let angle = out[1].atan2(out[0]).to_degrees();
        if let Some(before) = before {
            turned += (angle - before + 540.0_f32).rem_euclid(360.0) - 180.0;
        }
        before = Some(angle);
    }
    let speed = length(drive.body()?.body.vel);
    check(
        (stride - 1.6).abs() < 0.05
            && (droid[2] - 1.3).abs() < 0.1
            && droid[0] - from > 10.0
            && turned.abs() > 360.0
            && off < 1.5
            && (speed - 18.0).abs() < 1.0,
        format!(
            "two steps bring the droid {stride:.2} m ahead, and its middle is {:.2} m over the ground. The tram went {:.0} degrees around at {speed:.1} m/s and was {off:.2} m off its round track at most",
            droid[2],
            turned.abs()
        ),
    )
}

/// The probe group `wheels and legs`.
pub fn probes() -> Checks {
    vec![
        ("a rover stands on its wheels", stands()),
        ("a rover has the speeds of its record", drives()),
        ("a tank turns on the spot and a rover does not", turns()),
        ("a rover holds the road in a fast turn", at_speed()),
        ("a rover drives up a ramp and parks on it", climbs()),
        ("a rover drives over a curb", curb()),
        ("a rover lands on its wheels", jumps()),
        ("a motorcycle leans into a turn", leans()),
        ("a walker walks in whole steps", walks()),
        ("a walker climbs only what it can", walks_uphill()),
        ("a train follows its rails", train()),
        (
            "a train follows its rails into the next area",
            through_doorways(),
        ),
        ("a racer stays on its track", races()),
        ("the walker and the tram of the sample mod", sample()),
        (
            "a walker stands on a moon without air",
            stands_without_air(),
        ),
        ("wrong wheels and paths are refused", refused()),
        ("wheels and paths out of reach are refused", out_of_reach()),
        ("a rover handles the same with long ticks", steady(ROVER)),
        ("a tank handles the same with long ticks", steady(TANK)),
        ("a walker handles the same with long ticks", steady(WALKER)),
        ("a train goes the same with long ticks", steady(TRAIN)),
    ]
}
