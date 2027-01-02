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

/// What one frame of the mouse and the keys did.
struct Steered {
    /// Degrees the view turns, which aims the turret (`Read::turn`).
    turn: Option<Vec2>,
    /// [Right] still reads as held, and was not made into [Forward].
    right: bool,
    /// Degrees the camera turned around the character.
    camera: f32,
}

/// Runs the real `steer` and `PlayerInput::read` for one frame in a window
/// that has the mouse. Always Face Forward is off, the weapons are away and
/// the mouse moves to the right.
///
/// `minigame` puts the player in one. `right` is [Right] held. `steered`
/// false leaves out `steer` and keeps the orbit of a character standing
/// still, as it was on the frame before the minigame began.
fn steered(minigame: bool, right: bool, steered: bool) -> Result<Steered, String> {
    use crate::sim_host::{Look, PlayerInput, PresentedSnapshot};
    use bevy::input::mouse::AccumulatedMouseMotion;
    use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

    fn read(input: PlayerInput, presented: Res<PresentedSnapshot>) -> crate::sim_host::Read {
        let ahead = Look {
            pitch: 0.0,
            yaw: 0.0,
        };
        input.read(presented.0.current(), sim::Seat(0), ahead)
    }

    let mut snapshot = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    snapshot.minigame = minigame.then(sim::minigame::Course::default);
    let mut world = Scene::new().world;
    world.insert_resource(PresentedSnapshot(sim::Presented::new(snapshot), Vec::new()));
    world.insert_resource(crate::scene::Headless(false));
    world.insert_resource(AccumulatedMouseMotion {
        delta: Vec2::new(100.0, 0.0),
    });
    world.spawn((
        PrimaryWindow,
        CursorOptions {
            grab_mode: CursorGrabMode::Locked,
            ..default()
        },
    ));
    let mut actions = Actions::default();
    actions.set_held(Action::Right, right);
    world.insert_resource(actions);
    world.insert_resource(Orbit {
        free: true,
        may_stand: true,
        standing: !steered,
        ..default()
    });
    let failed = |error| format!("a system did not run: {error}");
    if steered {
        world.run_system_once(steer).map_err(failed)?;
    }
    let read = world.run_system_once(read).map_err(failed)?;
    Ok(Steered {
        turn: read.turn,
        right: read
            .actions
            .is_some_and(|actions| actions.held(Action::Right)),
        camera: world.resource::<Orbit>().yaw,
    })
}

/// Checks one `steered` frame. In a minigame the mouse must turn the view
/// and not the camera, and [Right] must reach the game when it is `right`.
fn minigame_frame(right: bool, steer: bool) -> Result<String, String> {
    let frame = steered(true, right, steer)?;
    check(
        frame.turn.is_some_and(|turn| turn.x > 0.0) && frame.camera == 0.0 && frame.right == right,
        format!(
            "the mouse turned the view {:?} and the camera {:.1} degrees, and [Right] reads as held: {}",
            frame.turn, frame.camera, frame.right
        ),
    )
}

/// The same mouse outside a minigame turns the camera around the standing
/// character, and the character's view stays.
fn standing_frame() -> Result<String, String> {
    let frame = steered(false, false, true)?;
    check(
        frame.turn.is_none() && frame.camera != 0.0,
        format!(
            "the mouse turned the view {:?} and the camera {:.1} degrees",
            frame.turn, frame.camera
        ),
    )
}

/// The mouse and the keys in a turret game or a swoop race with Always Face
/// Forward off.
pub fn minigame_probes() -> Checks {
    vec![
        (
            "the mouse aims the turret with no key held",
            minigame_frame(false, true),
        ),
        (
            "the mouse and a movement key both reach the minigame",
            minigame_frame(true, true),
        ),
        (
            "a camera left turning around the character does not take the mouse",
            minigame_frame(false, false),
        ),
        (
            "outside a minigame the mouse turns the camera around the character",
            standing_frame(),
        ),
    ]
}
