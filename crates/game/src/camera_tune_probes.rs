//! The orbit the movement keys aim by while Always Face Forward is off
//! (`Orbit::yaw`), through a walk to a target that turns the character
//! under the camera.
//!
//! Each frame runs the real `steer` and `play_view::settle_orbit`. The
//! character's view and the camera's own heading around it are modelled as
//! `sim_host` and `play_view` move them. A turn handed to the character
//! turns the view, unless a walk to a target steers the character in its
//! place (`target_view::steer`). The walk then turns the view to the
//! target. The mouse turns the camera's heading, and while the character
//! attacks (`Orbit::facing`) the view as well. In a saber lock the sim undoes
//! every turn of the view, and `play_view::keep_camera` is told how far. The
//! camera reports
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
    /// The orbit key held.
    orbit: bool,
    /// [Attack] held.
    attack: bool,
    /// The sim holds the character's facing, as in a saber lock.
    locked: bool,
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
        actions.set_held(Action::Orbit, input.orbit);
        actions.set_held(Action::Attack, input.attack);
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
            None => {
                let mouse = if orbit.facing { orbit.turned.x } else { 0.0 };
                let turn = -orbit.hand.x - mouse;
                let undone = if input.locked { -turn } else { 0.0 };
                self.view = around(self.view + turn + undone);
                crate::play_view::keep_camera(&mut orbit, [undone, 0.0]);
            }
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

/// The camera turned 10 degrees a frame up to the frame before [Forward]
/// goes down. The character must run where the camera looks, with none of
/// the last frame's turn lost.
fn turn_then_run() -> Result<String, String> {
    let mut scene = Scene::new();
    let look = Input {
        look: 10.0,
        ..Input::default()
    };
    scene.run(5, look)?;
    let forward = Input {
        forward: true,
        ..Input::default()
    };
    scene.run(1, forward)?;
    let (heading, off) = (scene.heading, scene.off());
    check(
        (heading + 50.0).abs() < NEAR && off.abs() < NEAR,
        format!("the camera looks at {heading:.1} degrees, the character {off:.1} from there"),
    )
}

/// The camera turned 90 degrees aside, then [Forward], or [Attack] with the
/// camera still turning (`attack`), held through a saber lock that holds the
/// character's facing. When the lock ends the character must face where the
/// camera looks.
fn held_through_lock(attack: bool) -> Result<String, String> {
    let mut scene = Scene::new();
    let look = Input {
        look: 10.0,
        ..Input::default()
    };
    scene.run(9, look)?;
    let lock = Input {
        forward: !attack,
        attack,
        look: if attack { 1.0 } else { 0.0 },
        locked: true,
        ..Input::default()
    };
    scene.run(30, lock)?;
    let held = scene.off();
    let after = Input {
        look: 0.0,
        locked: false,
        ..lock
    };
    scene.run(2, after)?;
    let off = scene.off();
    check(
        (held - if attack { 120.0 } else { 90.0 }).abs() < NEAR && off.abs() < NEAR,
        format!("{held:.1} degrees from the camera in the lock, {off:.1} after it"),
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
        (
            "forward right after a turn of the camera runs where the camera looks",
            turn_then_run(),
        ),
        (
            "forward held through a saber lock runs where the camera looks",
            held_through_lock(false),
        ),
        (
            "an attack held through a saber lock turns the character to the camera",
            held_through_lock(true),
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
    let mut actions = Actions::default();
    actions.set_held(Action::Right, right);
    let orbit = Orbit {
        free: true,
        may_stand: true,
        standing: !steered,
        ..default()
    };
    read_frame(minigame, actions, orbit, steered)
}

/// `steered`'s frame with the input `actions` and the orbit `orbit`.
fn read_frame(
    minigame: bool,
    actions: Actions,
    orbit: Orbit,
    steered: bool,
) -> Result<Steered, String> {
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
    world.insert_resource(actions);
    world.insert_resource(orbit);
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

/// The right stick is pushed up while the camera glides into the own eyes.
/// With the orbit key held (`key`) the push was zooming, and must not turn the
/// character's view up. Without the key it turns the view up as always.
fn push_while_entering(key: bool) -> Result<String, String> {
    let mut actions = Actions::default();
    actions.set_held(Action::Orbit, key);
    actions.turn = Vec2::new(0.0, -5.0);
    let orbit = Orbit {
        free: true,
        entering: true,
        ..default()
    };
    let turn = read_frame(false, actions, orbit, true)?.turn;
    check(
        turn.is_some_and(|turn| turn.x > 0.0 && (turn.y == 0.0) == key),
        format!("the mouse and the stick turned the view {turn:?}"),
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

/// One frame of `steer` with the camera turned 90 degrees around the
/// character standing free of it (Always Face Forward off), unless `loose`
/// is false. `held` are the keys held and `buttons` what the action bar or
/// the power wheel holds down (button bits and hold bits). `entering` is a glide into the own eyes under
/// way. Returns the orbit after the frame.
fn turned_frame(used: (&[Action], (u16, u16)), state: (bool, bool)) -> Result<Orbit, String> {
    turned_in(Scene::new().world, used, state)
}

/// `turned_frame` with the power wheel open, the keys `held` and a glide into
/// the own eyes under way if `entering`.
fn wheel_open_frame(held: &[Action], entering: bool) -> Result<Orbit, String> {
    let mut world = Scene::new().world;
    world.insert_resource(crate::hud_api::ActionWheelState {
        open: true,
        ..default()
    });
    turned_in(world, (held, (0, 0)), (true, entering))
}

/// `turned_frame` in `world`.
fn turned_in(
    mut world: World,
    (held, (buttons, holds)): (&[Action], (u16, u16)),
    (loose, entering): (bool, bool),
) -> Result<Orbit, String> {
    let mut actions = Actions::default();
    for &action in held {
        actions.set_held(action, true);
    }
    world.insert_resource(actions);
    world.insert_resource(crate::hud_api::BarUse {
        buttons,
        holds,
        ..default()
    });
    world.insert_resource(Orbit {
        free: true,
        may_stand: loose && !entering,
        loose,
        standing: loose,
        entering,
        yaw: 90.0,
        ..default()
    });
    world
        .run_system_once(steer)
        .map_err(|error| format!("steer did not run: {error}"))?;
    world
        .remove_resource::<Orbit>()
        .ok_or_else(|| "no orbit".to_string())
}

/// The camera turned 30 degrees aside, then a walk to a target that turns the
/// character 60 degrees with the power wheel open, or with the orbit key held
/// (`wheel` false). The orbit must end as far from the character's facing as
/// the camera is, so the next attack turns the character to the camera.
fn walk_meanwhile(wheel: bool) -> Result<String, String> {
    let mut scene = Scene::new();
    let look = Input {
        look: 10.0,
        ..Input::default()
    };
    scene.run(3, look)?;
    scene.run(20, Input::default())?;
    scene
        .world
        .insert_resource(crate::hud_api::ActionWheelState {
            open: wheel,
            ..default()
        });
    let walk = Input {
        walk: Some(60.0),
        orbit: !wheel,
        ..Input::default()
    };
    scene.run(30, walk)?;
    let (yaw, off) = (scene.world.resource::<Orbit>().yaw, scene.off());
    check(
        off.abs() > 60.0 && around(yaw + off).abs() < NEAR,
        format!("the character faces {off:.0} degrees from the camera, the orbit is at {yaw:.0}"),
    )
}

/// `held` pressed on a walk to a target, with the camera turned 90 degrees
/// around the character. The button Block shares with the alternate attack
/// blocks if the character can block (`blocks`), and attacks if not.
fn walk_frame(held: &[Action], blocks: bool) -> Result<Orbit, String> {
    let mut world = Scene::new().world;
    world.insert_resource(Autopilot {
        command: Some(sim::Command::default()),
        breaks: sim::target::WALK_BREAKS,
        ..default()
    });
    let mut actions = Actions::default();
    actions.block_shared = true;
    for &action in held {
        actions.set_held(action, true);
    }
    world.insert_resource(actions);
    world.insert_resource(Orbit {
        free: true,
        may_stand: true,
        loose: true,
        blocks,
        yaw: 90.0,
        ..default()
    });
    world
        .run_system_once(steer)
        .map_err(|error| format!("steer did not run: {error}"))?;
    world
        .remove_resource::<Orbit>()
        .ok_or_else(|| "no orbit".into())
}

/// One frame of `steer` with the keys `held`, for a character that was
/// running with the camera turned 90 degrees around it, while a Force power
/// of its own is under way (`Orbit::aimed`).
fn aimed_frame(held: &[Action]) -> Result<Orbit, String> {
    let mut world = Scene::new().world;
    let mut actions = Actions::default();
    for &action in held {
        actions.set_held(action, true);
    }
    world.insert_resource(actions);
    world.insert_resource(Orbit {
        free: true,
        may_stand: true,
        loose: true,
        running: true,
        aimed: true,
        yaw: 90.0,
        ..default()
    });
    world
        .run_system_once(steer)
        .map_err(|error| format!("steer did not run: {error}"))?;
    world
        .remove_resource::<Orbit>()
        .ok_or_else(|| "no orbit".into())
}

/// The action bar uses `button` during a revive, with the camera turned 90
/// degrees around the character.
fn revive_frame(button: u16) -> Result<Orbit, String> {
    let mut world = Scene::new().world;
    world.insert_resource(Autopilot {
        command: Some(sim::Command::default()),
        breaks: sim::target::HOLD_BREAKS,
        ..default()
    });
    turned_in(world, (&[], (button, 0)), (true, false))
}

/// Block held by a character that stands with the camera turned 90 degrees
/// around it. `blocks` is whether it can block with what it has in hand.
fn block_frame(blocks: bool) -> Result<Orbit, String> {
    let mut world = Scene::new().world;
    let mut actions = Actions::default();
    actions.set_held(Action::Block, true);
    world.insert_resource(actions);
    world.insert_resource(Orbit {
        free: true,
        may_stand: true,
        loose: true,
        blocks,
        yaw: 90.0,
        ..default()
    });
    world
        .run_system_once(steer)
        .map_err(|error| format!("steer did not run: {error}"))?;
    world
        .remove_resource::<Orbit>()
        .ok_or_else(|| "no orbit".into())
}

/// The view cuts to the own eyes while the character runs along `key` with
/// Always Face Forward off. The next `steer` must hand it no turn.
fn cut_while_running(key: Action, yaw: f32) -> Result<String, String> {
    let mut world = Scene::new().world;
    let mut actions = Actions::default();
    actions.set_held(key, true);
    world.insert_resource(actions);
    let mut orbit = Orbit {
        free: true,
        may_stand: true,
        loose: true,
        running: true,
        yaw,
        ..default()
    };
    orbit.drop_turn();
    world.insert_resource(orbit);
    world
        .run_system_once(steer)
        .map_err(|error| format!("steer did not run: {error}"))?;
    let orbit = world.resource::<Orbit>();
    check(
        orbit.hand == Vec2::ZERO && orbit.yaw == 0.0,
        format!(
            "handed {:.0} degrees, turned {:.0}",
            orbit.hand.x, orbit.yaw
        ),
    )
}

/// A glide ends in the own eyes while the player is locked on, with the
/// lock-on's camera turned 15 degrees around the character. The next `steer`
/// must not turn the head aside by it.
fn into_eyes_locked_on() -> Result<String, String> {
    let mut world = Scene::new().world;
    world.insert_resource(crate::hud_api::ActionLockState {
        on: true,
        orbit: Some(15.0),
        ..default()
    });
    let mut orbit = Orbit {
        free: true,
        yaw: 15.0,
        ..default()
    };
    orbit.drop_turn();
    world.insert_resource(orbit);
    world
        .run_system_once(steer)
        .map_err(|error| format!("steer did not run: {error}"))?;
    let orbit = world.resource::<Orbit>();
    check(
        orbit.hand == Vec2::ZERO && orbit.yaw == 0.0,
        format!(
            "handed {:.0} degrees, turned {:.0}",
            orbit.hand.x, orbit.yaw
        ),
    )
}

/// An attack, then the orbit key held for `seconds` and the camera turned 90
/// degrees around the character, then the key let go. `attacking` holds the
/// attack throughout.
fn orbit_after_attack(seconds: f32, attacking: bool) -> Result<Orbit, String> {
    let mut world = Scene::new().world;
    world.insert_resource(Orbit {
        free: true,
        may_stand: true,
        ..default()
    });
    let attack = [Action::Attack].into_iter().filter(|_| attacking);
    let frames: [(Vec<Action>, f32); 3] = [
        (vec![Action::Attack], 0.016),
        (attack.clone().chain([Action::Orbit]).collect(), seconds),
        (attack.collect(), 0.016),
    ];
    for (index, (held, seconds)) in frames.into_iter().enumerate() {
        if index == 2 {
            world.resource_mut::<Orbit>().yaw = 90.0;
        }
        let mut actions = Actions::default();
        for action in held {
            actions.set_held(action, true);
        }
        world.insert_resource(actions);
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_secs_f32(seconds));
        world.insert_resource(time);
        world
            .run_system_once(steer)
            .map_err(|error| format!("steer did not run: {error}"))?;
    }
    world
        .remove_resource::<Orbit>()
        .ok_or_else(|| "no orbit".into())
}

/// What turns a character to face where the camera looks, in the same frame:
/// an attack, a Force power or the wrist launcher with Always Face Forward off, and a glide into
/// the own eyes, also with the orbit key held and with Always Face Forward
/// on. With nothing used the camera stays free of the character, and the
/// orbit key alone keeps its turn.
pub fn turn_probes() -> Checks {
    let power = sim::input::buttons::FORCE_POWER;
    let handed = |orbit: Orbit| {
        check(
            orbit.hand.x == -90.0 && orbit.yaw == 0.0 && !orbit.held,
            format!(
                "handed {:.0} degrees, the camera keeps {:.0}, orbit held: {}",
                orbit.hand.x, orbit.yaw, orbit.held
            ),
        )
    };
    let kept = |orbit: Orbit| {
        check(
            orbit.hand == Vec2::ZERO && orbit.yaw == 90.0,
            format!(
                "handed {:.0} degrees, the camera keeps {:.0}",
                orbit.hand.x, orbit.yaw
            ),
        )
    };
    vec![
        (
            "an attack turns the character to the camera",
            turned_frame((&[Action::Attack], (0, 0)), (true, false)).and_then(handed),
        ),
        (
            "a push of the stick that zoomed into the eyes does not tilt the view",
            push_while_entering(true),
        ),
        (
            "a push of the stick on a glide into the eyes tilts the view",
            push_while_entering(false),
        ),
        (
            "a Force power turns the character to the camera",
            turned_frame((&[], (power, 0)), (true, false)).and_then(handed),
        ),
        (
            "the wrist launcher turns the character to the camera",
            turned_frame((&[], (0, sim::holds::LAUNCHER)), (true, false)).and_then(handed),
        ),
        (
            "standing with nothing used keeps the camera free",
            turned_frame((&[], (0, 0)), (true, false)).and_then(kept),
        ),
        (
            "a glide into the eyes turns the character to the camera",
            turned_frame((&[], (0, 0)), (true, true)).and_then(handed),
        ),
        (
            "a glide into the eyes with the orbit key held turns it too",
            turned_frame((&[Action::Orbit], (0, 0)), (true, true)).and_then(handed),
        ),
        (
            "a glide into the eyes turns it with Always Face Forward on",
            turned_frame((&[Action::Orbit], (0, 0)), (false, true)).and_then(handed),
        ),
        (
            "a cut to first person while running left turns nothing",
            cut_while_running(Action::Left, -90.0),
        ),
        (
            "a glide into the eyes while locked on ends looking at the enemy",
            into_eyes_locked_on(),
        ),
        (
            "a cut to first person while running back turns nothing",
            cut_while_running(Action::Backward, 180.0),
        ),
        (
            "a walk with the power wheel open leaves the orbit at the camera",
            walk_meanwhile(true),
        ),
        (
            "a walk with the orbit key held leaves the orbit at the camera",
            walk_meanwhile(false),
        ),
        (
            "a block turns the character to the camera",
            block_frame(true).and_then(handed),
        ),
        (
            "Block held with a blaster keeps the camera free",
            block_frame(false).and_then(kept),
        ),
        (
            "a medpac used during a revive keeps the camera's turn",
            revive_frame(sim::input::buttons::MEDPAC).and_then(kept),
        ),
        (
            "a Force power used during a revive turns the character to the camera",
            revive_frame(power).and_then(handed),
        ),
        (
            "a block on a walk to a target keeps the camera's turn",
            walk_frame(&[Action::Block], true).and_then(kept),
        ),
        (
            "the shared button blocking on a walk keeps the camera's turn",
            walk_frame(&[Action::AltAttack, Action::Block], true).and_then(kept),
        ),
        (
            "the shared button attacking on a walk turns the character",
            walk_frame(&[Action::AltAttack, Action::Block], false).and_then(handed),
        ),
        (
            "a pad's own alternate attack on a walk turns the character",
            walk_frame(&[Action::AltAttack], true).and_then(handed),
        ),
        (
            "an attack on a walk turns the character",
            walk_frame(&[Action::Attack], true).and_then(handed),
        ),
        (
            "a Force power under way turns the character to the camera",
            aimed_frame(&[]).and_then(handed),
        ),
        (
            "a Force power with the orbit key held keeps the run",
            aimed_frame(&[Action::Left, Action::Orbit]).and_then(|orbit| {
                check(
                    orbit.running && orbit.hand == Vec2::ZERO,
                    format!("running {}, handed {:?}", orbit.running, orbit.hand),
                )
            }),
        ),
        (
            "the orbit key after an attack leaves the camera where it is",
            orbit_after_attack(1.0, false).and_then(kept),
        ),
        (
            "the orbit key let go just after an attack leaves it there too",
            orbit_after_attack(0.1, false).and_then(kept),
        ),
        (
            "the orbit key let go with an attack held turns the character",
            orbit_after_attack(0.1, true).and_then(handed),
        ),
        (
            "an attack with the power wheel open turns the character",
            wheel_open_frame(&[Action::Attack], false).and_then(handed),
        ),
        (
            "a glide into the eyes with the power wheel open turns it too",
            wheel_open_frame(&[], true).and_then(handed),
        ),
        (
            "the power wheel open alone keeps the camera's turn",
            wheel_open_frame(&[], false).and_then(kept),
        ),
        (
            "the orbit key alone keeps the camera's turn",
            turned_frame((&[Action::Orbit], (0, 0)), (false, false)).and_then(kept),
        ),
    ]
}
