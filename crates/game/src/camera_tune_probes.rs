//! The orbit the movement keys aim by while Always Face Forward is off
//! (`Orbit::yaw`), through a walk to a target that turns the character
//! under the camera.
//!
//! Each frame runs the real `steer` and `play_view::settle_orbit`. The
//! character's view and the camera's own heading around it are modelled as
//! `sim_host` and `play_view` move them. A turn handed to the character
//! turns the view, unless a walk to a target steers the character in its
//! place (`target_view::steer`). The walk then turns the view to the
//! target. The mouse turns only the camera's heading. The camera reports
//! how far its heading lies from the view (`View::free_orbit`) once no
//! handed turn is still being caught up with.

use bevy::ecs::system::RunSystemOnce;
use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use sim::probe::{Checks, check};

use super::{Orbit, around, steer};
use crate::pad::Actions;
use crate::settings::Action;
use crate::target_view::Autopilot;

/// The frames a turn handed to the character keeps the camera from
/// reporting its heading (`play_view::OWED_MS`, 250 ms, at 60 frames a
/// second).
const HOLD_FRAMES: u32 = 15;
/// The most a walk to a target turns the character in one frame (degrees).
const WALK_TURN: f32 = 10.0;
/// How far from the camera's heading the character may still face as it
/// runs (degrees).
const NEAR: f32 = 1.0;

/// One frame of the player's input.
#[derive(Clone, Copy, Default)]
struct Input {
    /// Degrees the mouse turns the camera to the right.
    look: f32,
    /// [Forward] held.
    forward: bool,
    /// A walk to a target under way, turning the character toward this yaw
    /// (degrees, to the left above 0).
    walk: Option<f32>,
}

/// The character's view and the camera's own heading (yaw, degrees, to
/// the left above 0), and the orbit's world.
struct Scene {
    world: World,
    view: f32,
    heading: f32,
    free_orbit: Option<f32>,
    hold: u32,
}

impl Scene {
    /// The character standing with its weapons away and Always Face Forward
    /// off, the camera right behind it.
    fn new() -> Self {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        world.init_resource::<Orbit>();
        world.init_resource::<Actions>();
        world.init_resource::<Autopilot>();
        world.init_resource::<Messages<MouseWheel>>();
        Self {
            world,
            view: 0.0,
            heading: 0.0,
            free_orbit: Some(0.0),
            hold: 0,
        }
    }

    /// One frame: `steer` (PreUpdate), the character's tick (Update), then
    /// the orbit settled and the camera followed (PostUpdate).
    fn frame(&mut self, input: Input) -> Result<(), String> {
        let mut actions = Actions::default();
        actions.look = Vec2::new(input.look, 0.0);
        actions.set_held(Action::Forward, input.forward);
        self.world.insert_resource(actions);
        self.world.resource_mut::<Autopilot>().command =
            input.walk.map(|_| sim::Command::default());
        {
            let mut orbit = self.world.resource_mut::<Orbit>();
            orbit.free = true;
            orbit.may_stand = true;
        }
        self.world
            .run_system_once(steer)
            .map_err(|error| format!("steer did not run: {error}"))?;
        let mut orbit = self.world.resource_mut::<Orbit>();
        // A key held breaks the walk (`sim::target::steer`). Otherwise the
        // walk's turn replaces the turn handed to the character.
        match input.walk.filter(|_| !input.forward) {
            Some(to) => self.view += around(to - self.view).clamp(-WALK_TURN, WALK_TURN),
            None => self.view = around(self.view - orbit.hand.x),
        }
        crate::play_view::settle_orbit(&mut orbit, self.free_orbit);
        self.heading = around(self.heading - orbit.turned.x);
        if orbit.hand != Vec2::ZERO {
            self.hold = HOLD_FRAMES;
        }
        self.free_orbit = (self.hold == 0).then(|| around(self.heading - self.view));
        self.hold = self.hold.saturating_sub(1);
        Ok(())
    }

    /// Runs `frames` frames of `input`.
    fn run(&mut self, frames: u32, input: Input) -> Result<(), String> {
        (0..frames).try_for_each(|_| self.frame(input))
    }

    /// How far the character faces from where the camera looks (degrees).
    fn off(&self) -> f32 {
        around(self.view - self.heading)
    }
}

/// The player turns the camera 30 degrees to the right around the standing
/// character, picks an object 60 degrees to the left and starts the walk
/// there, then plays `then` and holds [Forward] for 10 frames. The
/// character must run where the camera looks.
fn walk_then_run(then: &[(u32, Input)]) -> Result<String, String> {
    let walk = Input {
        walk: Some(60.0),
        ..Input::default()
    };
    let forward = Input {
        forward: true,
        ..Input::default()
    };
    let mut scene = Scene::new();
    scene.run(
        3,
        Input {
            look: 10.0,
            ..Input::default()
        },
    )?;
    scene.run(20, Input::default())?;
    scene.run(30, walk)?;
    let walked = scene.off();
    for &(frames, input) in then {
        scene.run(frames, input)?;
    }
    scene.run(10, forward)?;
    let off = scene.off();
    check(
        off.abs() < NEAR,
        format!(
            "the walk turned the character {walked:.0} degrees from the camera, and after [Forward] it faces {off:.1} degrees from where the camera looks"
        ),
    )
}

/// The orbit's probes.
pub fn orbit_probes() -> Checks {
    let forward = Input {
        forward: true,
        walk: Some(60.0),
        ..Input::default()
    };
    vec![
        (
            "forward during a walk to a target runs where the camera looks",
            walk_then_run(&[(1, forward)]),
        ),
        (
            "forward as a walk to a target ends runs where the camera looks",
            walk_then_run(&[]),
        ),
        (
            "forward after a walk to a target and a rest runs where the camera looks",
            walk_then_run(&[(20, Input::default())]),
        ),
    ]
}
