//! What moves on a vehicle besides its body: the wheels, which roll, steer and
//! go up and down on their springs, and the legs of a walker.
//!
//! A wheel is a node of the model. The record of a vehicle with a model names the
//! nodes, and the boxes that are drawn without a model have a wheel for each one
//! of the record (`boxes`).

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use kjk_game::fx_model::{self, Spawned};
use kjk_game::hud_api::DrawnCraft;
use sim::minigame::Anim;
use vehicle_api::VehicleDef;

/// A wheel that moved further than this between two frames was put somewhere
/// else, and it did not roll there. In metres.
const PUT_M: f32 = 5.0;

/// How quickly a wheel goes to the height and the angle that the simulation has
/// for it, in shares of the way in a second. The simulation tells them less often
/// than a frame is drawn.
const FOLLOW_HZ: f32 = 30.0;

/// A walker that is slower than this stands, in metres per second.
const STANDS_M_S: f32 = 0.05;

/// The animations of walkers. The first one that the model has is used. The
/// second names are those of KOTOR's creatures.
const WALKS: [&str; 2] = ["walk", "cwalk"];
const STANDS: [&str; 4] = ["pause1", "cpause1", "pause", "stand"];

/// The clock of the walk starts here, in milliseconds. A walk that has gone on
/// for longer than a clip takes to blend in is drawn exactly where the legs are,
/// and there has to be room for that before the first frame.
const LONG_AGO_MS: f64 = 1.0e7;
/// How many rounds a walk has gone on for.
const ROUNDS: f64 = 100.0;

/// A wheel of a drawn vehicle.
struct Wheel {
    /// Its place in the record.
    nth: usize,
    /// The node of the model.
    node: usize,
    /// The middle of the wheel, seen from the vehicle, in metres.
    at: Vec3,
    radius: f32,
    steers: bool,
    /// How the node is turned in the vehicle when the wheel stands straight.
    turn: Quat,
    /// The top of the vehicle, along the axes of the node's parent.
    top: Vec3,
    /// Where the wheel was in the last frame, in the area.
    was: Option<Vec3>,
    rolled: f32,
    up: f32,
    steering: f32,
}

/// The parts of one drawn vehicle that move.
#[derive(Default)]
pub struct Parts {
    wheels: Vec<Wheel>,
    walk: Option<&'static str>,
    stand: Option<&'static str>,
}

/// How the node `at` of the model is turned when no clip plays.
fn turn_of(model: &ModelIr, at: usize) -> Quat {
    let mut turn = Quat::IDENTITY;
    let mut next = Some(at);
    // A model has no more nodes in one line than it has nodes.
    for _ in 0..model.nodes.len() {
        let Some(node) = next.and_then(|at| model.nodes.get(at)) else {
            break;
        };
        turn = Quat::from_array(node.rotation) * turn;
        next = node.parent;
    }
    turn
}

impl Parts {
    /// The parts of `vehicle`, which is drawn as `model`. `place` is how the model
    /// is turned in the vehicle.
    pub fn of(vehicle: &VehicleDef, spawned: &Spawned, place: Quat) -> Self {
        let model = &spawned.model.placed.ir;
        let find = |name: &str| {
            let mut nodes = model.nodes.iter();
            nodes.position(|node| node.name.eq_ignore_ascii_case(name))
        };
        let wheels = (vehicle.wheels.iter().enumerate())
            .filter_map(|(nth, wheel)| {
                let node = match &wheel.node {
                    Some(name) => find(name),
                    None => find(&crate::boxes::wheel_name(nth)),
                }?;
                let parent = model.nodes[node].parent;
                let parent = parent.map_or(Quat::IDENTITY, |parent| turn_of(model, parent));
                Some(Wheel {
                    nth,
                    node,
                    at: Vec3::from_array(wheel.at),
                    radius: wheel.radius,
                    steers: wheel.steers,
                    turn: place * turn_of(model, node),
                    top: (place * parent).inverse() * Vec3::Z,
                    was: None,
                    rolled: 0.0,
                    up: 0.0,
                    steering: 0.0,
                })
            })
            .collect();
        let clip = |names: &'static [&'static str]| {
            (names.iter().copied()).find(|name| spawned.model.clips.contains_key(*name))
        };
        Self {
            wheels,
            walk: clip(&WALKS),
            stand: clip(&STANDS),
        }
    }

    /// The clips of a walker now.
    fn clips(&self, craft: &DrawnCraft, spawned: &Spawned, now_ms: f64) -> Vec<Anim> {
        let Some(stride) = craft.moving.stride else {
            return Vec::new();
        };
        let play = |name: &str, since: f64| Anim {
            name: name.into(),
            looping: true,
            overlay: false,
            since: since as u64,
        };
        let length = |name| {
            let clip = spawned.model.clips.get(name)?;
            Some(f64::from(clip.length) * 1_000.0)
        };
        let stands = craft.vel.length() < STANDS_M_S;
        if let Some(stand) = self.stand.filter(|_| stands) {
            return vec![play(stand, 0.0)];
        }
        let walk = self.walk.and_then(|walk| Some((walk, length(walk)?)));
        let walk =
            walk.map(|(walk, length)| play(walk, now_ms - (ROUNDS + f64::from(stride)) * length));
        walk.into_iter().collect()
    }

    /// Moves the parts of the vehicle that is drawn as `craft`. `seconds` is the
    /// time since the last frame and `now` that since the start of the game.
    pub fn animate(
        &mut self,
        spawned: &mut Spawned,
        craft: &DrawnCraft,
        (now, seconds): (f64, f32),
        transforms: &mut Query<&mut Transform>,
    ) {
        let now_ms = LONG_AGO_MS + now * 1_000.0;
        let clips = self.clips(craft, spawned, now_ms);
        if self.wheels.is_empty() && clips.is_empty() {
            return;
        }
        let follow = (FOLLOW_HZ * seconds).min(1.0);
        let mut turns = Vec::with_capacity(self.wheels.len());
        for wheel in &mut self.wheels {
            let steering = if wheel.steers {
                craft.moving.steering_deg.to_radians()
            } else {
                0.0
            };
            wheel.steering += (steering - wheel.steering) * follow;
            let up = craft.moving.wheels.get(wheel.nth).copied();
            wheel.up += (up.unwrap_or(0.0) - wheel.up) * follow;
            let at = craft.at + craft.rot * wheel.at;
            let steer = Quat::from_rotation_z(wheel.steering);
            if let Some(way) = wheel.was.map(|was| at - was)
                && way.length() < PUT_M
            {
                let ahead = craft.rot * steer * Vec3::X;
                let round = std::f32::consts::TAU;
                wheel.rolled = (wheel.rolled + way.dot(ahead) / wheel.radius) % round;
            }
            wheel.was = Some(at);
            let turn = steer * Quat::from_rotation_y(wheel.rolled);
            turns.push((wheel.node, wheel.turn.inverse() * turn * wheel.turn));
        }
        fx_model::animate(spawned, &clips, (now_ms, seconds), turns, transforms);
        for wheel in &self.wheels {
            if let Ok(mut transform) = transforms.get_mut(spawned.nodes[wheel.node]) {
                transform.translation += wheel.top * wheel.up;
            }
        }
    }
}
