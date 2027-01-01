//! Checks of what the models of vehicles hang from.

use bevy::ecs::world::CommandQueue;
use bevy::math::Affine3A;
use kjk_game::doorway_cut::{Cut, Opening};
use sim::probe::{Checks, check};
use vehicle_fixtures::Drive;

use super::*;

/// The eyes of somebody in a seat are this high over the middle of the seat, in metres.
const EYES_UP_M: f32 = 0.3;

/// The opening of the port of `vehicle` for a player in it, along the axes of the vehicle.
fn opening(vehicle: &VehicleDef) -> Option<Opening> {
    let port = vehicle.docks().next()?;
    let point = |at: [f32; 3]| Vec3::from_array(port.at.point(at).map(|part| part as f32));
    let middle = point([0.0; 3]);
    let [out, side, up] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| point(axis.to_array()) - middle);
    let turn = Mat3::from_cols(out, side, up);
    let [_, side, up] = port.half;
    Some(Opening {
        from_world: Affine3A::from_mat3_translation(turn, middle).inverse(),
        half: Vec2::new(side, up),
    })
}

/// The corners of the frame around the opening of `cabin` that are on the side of the player.
fn frame_of(cabin: &Inside, opening: &Opening) -> Vec<Vec3> {
    let corners = cabin.frames.iter().flat_map(|frame| {
        let ends = [frame.from, frame.to];
        (0..8).map(move |nth: usize| {
            Vec3::from_array(std::array::from_fn(|axis| ends[nth >> axis & 1][axis]))
        })
    });
    corners
        .filter(|at| opening.from_world.transform_point3(*at).x < 0.0)
        .collect()
}

/// A player in a pod looks through its port into another ship. The walls of the pod and the frame
/// around the port are drawn up to the edge of the opening. The outer side of a ship is left out
/// there, so the walls of the pod must not count as one. Open space would be around the opening.
fn frames_of_ports() -> Result<String, String> {
    let mut world = World::new();
    let mut queue = CommandQueue::default();
    let roots = Roots::spawn(&mut Commands::new(&mut queue, &world));
    queue.apply(&mut world);
    let drive = Drive::bike()?;
    let (mut said, mut is_right) = (Vec::new(), true);
    for vehicle in drive.level().vehicles().vehicles() {
        let is_pod = vehicle.inside.is_none() && !vehicle.seats.is_empty();
        let Some((cabin, opening)) = (vehicle.cabin().filter(|_| is_pod)).zip(opening(vehicle))
        else {
            continue;
        };
        let frame = frame_of(&cabin, &opening);
        let drawn_below = |root: Entity| {
            let cut = Cut::new(&[], &[opening]);
            let cut = match world.entity(root).contains::<Hulls>() {
                true => cut.for_hulls(),
                false => cut,
            };
            let seats = vehicle.seats.iter().map(|seat| seat.record.at);
            let eyes = seats.map(|at| Vec3::from_array(at) + Vec3::Z * EYES_UP_M);
            eyes.map(|eye| frame.iter().filter(|at| cut.draws(eye, **at)).count())
                .min()
                .unwrap_or(0)
        };
        let (as_room, as_hull) = (drawn_below(roots.rooms), drawn_below(roots.hulls));
        is_right &= !frame.is_empty() && as_room == frame.len() && as_hull < frame.len();
        said.push(format!(
            "{} shows {as_room} of {} corners of the frame around its port, and {as_hull} of them as a hull",
            vehicle.name,
            frame.len()
        ));
    }
    check(is_right && !said.is_empty(), said.join(". "))
}

/// The probe group `walls of pods`.
pub fn probes() -> Checks {
    vec![("the frame around the port of a pod", frames_of_ports())]
}
