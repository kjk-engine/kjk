//! Checks of the view through the port of a pod.

use std::sync::Arc;

use bevy::math::{DVec3, Quat, Vec2, Vec3};
use sim::probe::{Checks, check};
use vehicle_fixtures::hatches::{InPod, at_the_port};

use super::{Hatch, Open, Turning};
use crate::doorways::SeenDoorways;
use crate::sim_host::{OwnView, PresentedSnapshot};
use crate::vehicle_use::{self, DrawnCraft, SeatLook, Seated, VehicleUse, seat_camera};

/// The time of a frame, in seconds.
const FRAME_S: f32 = 1.0 / 60.0;

/// What the player's computer has while the player sits in the pod.
fn view_of(pod: &InPod) -> (OwnView, PresentedSnapshot) {
    let presented = sim::Presented::shared(Arc::clone(&pod.snapshot));
    let own = OwnView {
        presented: presented.clone(),
        fresh: Vec::new(),
        correction: [0.0; 3],
        followed: None,
        contacts: None,
        place: None,
        has_flights: false,
        ports: Arc::clone(&pod.told),
        others: Vec::new(),
        moved: None,
        walkers: None,
    };
    (own, PresentedSnapshot(presented, Vec::new()))
}

fn seat_of(pod: &InPod) -> Result<Seated, String> {
    vehicle_use::seated(&pod.snapshot, pod.level.vehicles(), pod.player)
        .ok_or_else(|| "the player sits in no pod".into())
}

/// The pod as it is drawn.
fn drawn(pod: &InPod) -> Result<DrawnCraft, String> {
    let moment = (&*pod.snapshot, &*pod.snapshot, 1.0);
    vehicle_use::between(pod.level.vehicles(), moment, pod.pod)
        .ok_or_else(|| "the pod is not drawn".into())
}

/// The port becomes a doorway in front of the pod. It is there only while the player sits in the
/// pod, and it is where the pod is drawn.
fn doorway() -> Result<String, String> {
    let pod = at_the_port()?;
    let (own, presented) = view_of(&pod);
    let seated = seat_of(&pod)?;
    let mut hatch = Hatch::default();
    let mut shown = |seated: Option<&Seated>| {
        let mut doorways = SeenDoorways::default();
        let shown = (&**pod.level.vehicles(), &mut doorways);
        hatch.show((&own, &presented), seated, shown);
        (hatch.0, doorways.0)
    };
    let (none, on_foot) = shown(None);
    let (open, doorways) = shown(Some(&seated));
    let open: Open = open.ok_or("the port is shut")?;
    let [doorway] = doorways[..] else {
        return Err(format!("the doorways are {doorways:?}"));
    };
    let mut craft = drawn(&pod)?;
    let off = |craft: &DrawnCraft, doorway: &crate::doorways::SeenDoorway| {
        let middle = Vec3::from(doorway.at.translation) - craft.at;
        let front = craft.rot * Vec3::X;
        let ahead = middle.dot(front);
        let out = Vec3::from(doorway.at.matrix3.x_axis);
        (middle - front * ahead).length() + out.distance(front)
    };
    let beside = off(&craft, &doorway);
    // The player's computer draws the pod a little further on and turned.
    craft.exact += DVec3::new(3.0, -2.0, 1.0);
    craft.at = craft.exact.as_vec3();
    craft.rot = Quat::from_rotation_z(0.2) * craft.rot;
    let moved = (open.doorway(&craft)).ok_or("the pod is too far away")?;
    let after = off(&craft, &moved);
    check(
        none.is_none()
            && on_foot.is_empty()
            && doorway.cell == pod.hall
            && doorway.half == moved.half
            && doorway.way != moved.way
            && beside < 0.01
            && after < 0.01,
        format!(
            "the doorway is {beside:.4} off the front of the pod, and {after:.4} off after the pod has moved. A player on foot sees {} doorways",
            on_foot.len()
        ),
    )
}

/// The camera is at the eyes of the player while the port is open. The console can still ask for
/// another camera, and without the port the seat has its usual one.
fn camera() -> Result<String, String> {
    let pod = at_the_port()?;
    let craft = drawn(&pod)?;
    let mut used = VehicleUse::default();
    used.seated = Some(seat_of(&pod)?);
    let inside = |used: &VehicleUse| {
        let look = SeatLook {
            view: [0.0; 3],
            fov: 60.0,
            is_first: false,
        };
        let camera = seat_camera(used, &craft, &pod.level, look);
        camera.map(|camera| camera.is_inside)
    };
    let before = inside(&used);
    used.looks_out = true;
    let open = inside(&used);
    check(
        before == Some(false) && open == Some(true),
        format!("the camera is inside of the pod: {before:?} before and {open:?} at the port"),
    )
}

/// Turns the view until it stands still. At the start it is `left` away from the port of `craft`,
/// and the player turns it by `own` in each frame. Returns the frames and how far the view is from
/// the port then.
fn turn_all(
    turning: &mut Turning,
    craft: sim::SimId,
    mut left: Vec2,
    own: Vec2,
) -> Result<(usize, f32), String> {
    for frame in 0..1_000 {
        left -= own;
        let turn = turning.step(Some((craft, left)), own, FRAME_S);
        if turn == Vec2::ZERO {
            return Ok((frame, left.length()));
        }
        left -= turn;
    }
    Err(format!("the view still turns {left} off the port"))
}

/// The view turns to the port once. A player who turns the view on the way keeps it until the pod
/// is at a port again. A small movement of the mouse does not stop the turn.
fn turns() -> Result<String, String> {
    let pod = at_the_port()?;
    let mut turning = Turning::default();
    let far = Vec2::new(-120.0, 30.0);
    let (frames, reached) = turn_all(&mut turning, pod.pod, far, Vec2::ZERO)?;
    let seconds = frames as f32 * FRAME_S;
    // The player looks away afterwards.
    let (later, _) = turn_all(&mut turning, pod.pod, far, Vec2::ZERO)?;
    // The pod leaves the port and comes to one again. The hand of the player shakes.
    turning.step(None, Vec2::ZERO, FRAME_S);
    let (_, shaken) = turn_all(&mut turning, pod.pod, far, Vec2::new(0.01, 0.0))?;
    // At the third port the player turns the view by one degree in each frame.
    turning.step(None, Vec2::ZERO, FRAME_S);
    let (stopped, away) = turn_all(&mut turning, pod.pod, far, Vec2::new(1.0, 0.0))?;
    check(
        reached < 1.0
            && (0.5..2.0).contains(&seconds)
            && later == 0
            && shaken < 1.0
            && (4..7).contains(&stopped)
            && away > 50.0,
        format!(
            "the view was {reached:.2} degrees off the port after {seconds:.2} s and turned for {later} frames later. It was {shaken:.2} degrees off with a hand that shakes. When the player turned it, it stopped after {stopped} frames and was {away:.0} degrees off"
        ),
    )
}

/// Whether the way from `from` to `to` meets the box between the corners `low` and `high`.
fn meets(from: Vec3, to: Vec3, (low, high): ([f32; 3], [f32; 3])) -> bool {
    let way = to - from;
    let (mut first, mut last) = (0.0_f32, 1.0_f32);
    for axis in 0..3 {
        let ends = [low[axis], high[axis]].map(|end| (end - from[axis]) / way[axis]);
        if way[axis] == 0.0 {
            if !(low[axis]..=high[axis]).contains(&from[axis]) {
                return false;
            }
            continue;
        }
        first = first.max(ends[0].min(ends[1]));
        last = last.min(ends[0].max(ends[1]));
    }
    first < last
}

/// Around every seat of a pod there are the walls of a cabin. The player looks through its hole at
/// the port, and sees a wall to each side.
fn cabins() -> Result<String, String> {
    let pod = at_the_port()?;
    let catalog = pod.level.vehicles();
    let (mut said, mut is_right) = (Vec::new(), true);
    for vehicle in catalog.vehicles() {
        let is_pod = vehicle.inside.is_none() && vehicle.inside_area().is_none();
        let Some(port) = vehicle.docks().next().filter(|_| is_pod) else {
            continue;
        };
        if vehicle.seats.is_empty() {
            continue;
        }
        let Some(cabin) = vehicle.cabin() else {
            is_right = false;
            said.push(format!("{} has no cabin", vehicle.name));
            continue;
        };
        let hits = |from: Vec3, to: Vec3| {
            let solids = cabin.walls.iter().map(|wall| (wall.from, wall.to));
            let frames = cabin.frames.iter().map(|frame| (frame.from, frame.to));
            solids.chain(frames).any(|one| meets(from, to, one))
        };
        // The places in the opening are up to 40 cm away from its middle.
        let around = [-0.4, 0.0, 0.4];
        let through = around.map(|side| {
            around.map(|up| DVec3::from_array(port.at.point([0.0, side, up])).as_vec3())
        });
        let seats = vehicle.seats.iter().filter(|seat| {
            let eyes = vehicle_use::eyes_in(&seat.record);
            let is_open = !(through.iter().flatten()).any(|at| hits(eyes, *at));
            let away = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * 100.0);
            let sides = [-away[0], away[1], -away[1], away[2], -away[2]];
            is_open && sides.into_iter().all(|side| hits(eyes, eyes + side))
        });
        let good = seats.count();
        is_right &= good == vehicle.seats.len();
        said.push(format!(
            "{} has {good} of {} seats with a free view through the port and walls around them",
            vehicle.name,
            vehicle.seats.len()
        ));
    }
    check(is_right && !said.is_empty(), said.join(". "))
}

pub fn probes() -> Checks {
    vec![
        ("the port of a pod is a doorway", doorway()),
        ("the camera looks through the port of a pod", camera()),
        ("the view turns to the port of a pod once", turns()),
        ("the walls around the seats of a pod", cabins()),
    ]
}
