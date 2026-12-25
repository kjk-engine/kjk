//! Scripted mouse cursor, mouse button/wheel, and keyboard input for headless
//! runs and Golden KOTOR Scenarios (`ui cursor`, `ui mouse`, `ui keys`).
//!
//! Zero overhead in windowed play: `inject` runs only when `Headless(true)`.

use std::collections::{BTreeSet, HashSet};

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use sim::Snapshot;
use sim::combat::items::Shelf;

use crate::pad::Actions;
use crate::settings::{Action as KeyAction, BAR};
use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap};

/// Where a headless run's scripted cursor aims (`ui cursor …`). Stays in place
/// until `ui cursor off`, matching a real physical mouse.
#[derive(Resource, Default, Debug, Clone)]
pub struct ScriptedPointer {
    pub aim: Option<PointerAim>,
    /// Last resolved logical window pixel `[x, y]`.
    pub resolved: Option<[f32; 2]>,
    /// Headless frame dimensions `[width, height]` in logical pixels.
    pub window: [f32; 2],
}

#[derive(Debug, Clone)]
pub enum PointerAim {
    Pixels([f32; 2]),
    /// Follows the `nth` (0-based) entity with matching tag (case-insensitive),
    /// re-projected each frame through `ViewCamera::project`.
    Entity {
        tag: String,
        nth: u8,
        height_m: Option<f32>,
    },
    /// Follows the centre of HUD control `tag`.
    Hud(String),
}

/// Queued scripted mouse & keyboard events injected into Bevy's real input
/// streams on the next `PreUpdate` in headless mode.
#[derive(Resource, Default, Debug)]
pub struct ScriptedInputQueue {
    /// Mouse buttons to press this frame and release on the next frame.
    tap_buttons: Vec<MouseButton>,
    /// Mouse buttons currently held down by `ui mouse hold`.
    held_buttons: HashSet<MouseButton>,
    /// Pending mouse button transitions to emit on the next `PreUpdate`.
    pending_mouse: Vec<(MouseButton, ButtonState)>,
    /// Pending mouse buttons tapped on the previous frame to release now.
    release_tap_buttons: Vec<MouseButton>,
    /// Pending mouse wheel notches (`+` up, `-` down).
    pending_wheel: Vec<f32>,
    /// Keys to press this frame and release on the next frame.
    tap_keys: Vec<KeyCode>,
    /// Keys currently held down by `ui keys hold`.
    held_keys: BTreeSet<KeyCode>,
    /// Pending key transitions to emit on the next `PreUpdate`.
    pending_keys: Vec<(KeyCode, ButtonState)>,
    /// Keys tapped on the previous frame to release now.
    release_tap_keys: Vec<KeyCode>,
}

impl ScriptedInputQueue {
    pub fn mouse_tap(&mut self, btn: MouseButton) {
        self.tap_buttons.push(btn);
    }

    pub fn mouse_hold(&mut self, btn: MouseButton) {
        if self.held_buttons.insert(btn) {
            self.pending_mouse.push((btn, ButtonState::Pressed));
        }
    }

    pub fn mouse_up(&mut self, btn: MouseButton) {
        if self.held_buttons.remove(&btn) {
            self.pending_mouse.push((btn, ButtonState::Released));
        }
    }

    pub fn mouse_wheel(&mut self, notches: f32) {
        self.pending_wheel.push(notches);
    }

    pub fn key_tap(&mut self, key: KeyCode) {
        self.tap_keys.push(key);
    }

    pub fn key_hold(&mut self, key: KeyCode) {
        if self.held_keys.insert(key) {
            self.pending_keys.push((key, ButtonState::Pressed));
        }
    }

    pub fn key_up(&mut self, key: KeyCode) {
        if self.held_keys.remove(&key) {
            self.pending_keys.push((key, ButtonState::Released));
        }
    }

    pub fn keys_up_all(&mut self) {
        let held: Vec<KeyCode> = self.held_keys.iter().copied().collect();
        self.held_keys.clear();
        for key in held {
            self.pending_keys.push((key, ButtonState::Released));
        }
    }
}

pub struct ScriptedInputPlugin;

impl Plugin for ScriptedInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScriptedPointer>()
            .init_resource::<ScriptedInputQueue>()
            .init_resource::<ScriptedPlayInput>()
            .add_systems(
                PreUpdate,
                inject.before(bevy::input::InputSystems).run_if(is_headless),
            )
            .add_systems(
                PreUpdate,
                apply_scripted_play
                    .in_set(crate::hud_api::ScriptedPlayApplied)
                    .in_set(crate::hud_api::Picked)
                    .after(crate::pad::Sampled),
            )
            .add_systems(
                Update,
                resolve
                    .before(crate::view_mods::ViewModsStepped)
                    .before(crate::ui_view::Stepped)
                    .run_if(is_headless),
            );
    }
}

/// How many item shelves have scripted keys (`Shelf::ALL`).
const SHELVES: usize = Shelf::ALL.len();

/// How far the player must turn the view with the mouse during a turn onto
/// an object stepped to (`target_view::LookTurn`) before the camera is
/// theirs again and the turn stops (degrees).
const TAKES_OVER_DEGREES: f32 = 3.0;

/// The fighting and moving keys a run's commands can hold (`ui key hold aim`).
const SCRIPTED_FIGHT: [(&str, KeyAction); 9] = [
    ("aim", KeyAction::Aim),
    ("attack", KeyAction::Attack),
    ("forward", KeyAction::Forward),
    ("backward", KeyAction::Backward),
    ("left", KeyAction::Left),
    ("right", KeyAction::Right),
    ("switch", KeyAction::SwitchWeapons),
    ("lock_on", KeyAction::LockOn),
    ("swap_shoulder", KeyAction::SwapShoulder),
];

/// Where a run's commands turn the view to (`ui look at`, `ui look to`).
#[derive(Debug, Clone, PartialEq)]
enum LookAt {
    Tagged(String),
    Angles { yaw: f32, pitch: f32 },
}

/// Where a run's commands steer the player to, as a hand on the mouse would:
/// a turn of the view alone (`ui face`), or a walk (`ui walk`).
#[derive(Debug, Clone, PartialEq)]
struct Steer {
    to: Toward,
    pitch: f32,
    walks: bool,
    /// For how long (seconds) a walk to a point has been held up, or below 0
    /// for how long it still goes round what holds it up, and on which side.
    held: f32,
    side: f32,
}

#[derive(Debug, Clone, PartialEq)]
enum Toward {
    Yaw(f32),
    /// Metres on the ground.
    Point(Vec2),
    /// The nearest one with the tag, wherever they go: the view turns so many
    /// degrees to the left of them, or the walk goes so many metres to the
    /// right of them.
    Tagged(String, f32),
}

impl Steer {
    fn new(to: Toward, pitch: f32, walks: bool) -> Self {
        Self {
            to,
            pitch,
            walks,
            held: 0.0,
            side: 1.0,
        }
    }

    /// How far the view turns in `dt` seconds for the player `me` (right and
    /// down), and whether the player walks. `None` once it is done. `them` is
    /// where the one with the tag is (metres).
    fn step(
        &mut self,
        me: &sim::motion::MotionState,
        them: Option<Vec2>,
        dt: f32,
    ) -> Option<(Vec2, bool)> {
        use sim::combat::mind;
        /// The fastest turn, in degrees a second.
        const FASTEST: f32 = 170.0;
        /// The part of what is left that one second would turn, were it even.
        const EASES: f32 = 5.0;
        const ARRIVED_M: f32 = 0.3;
        /// The bodies of two people who stand this close along an axis touch.
        const TOUCHES_M: f32 = 0.8;
        const DONE_DEGREES: f32 = 0.4;
        /// The player does not walk off before they about face the point.
        const FACES_DEGREES: f32 = 40.0;
        let here = on_ground(me);
        let bearing = |to: Vec2| (to - here).to_angle().to_degrees();
        let ran_into = matches!(self.to, Toward::Tagged(_, 0.0)) && self.walks;
        if ran_into && them.is_some_and(|to| (to - here).abs().max_element() < TOUCHES_M) {
            return None;
        }
        let (yaw, goal) = match &self.to {
            Toward::Yaw(yaw) => (*yaw, None),
            Toward::Point(to) => (bearing(*to), Some(*to)),
            Toward::Tagged(_, right) if self.walks => {
                let across = (them? - here).normalize_or_zero().perp();
                let to = them? - across * *right;
                (bearing(to), Some(to))
            }
            Toward::Tagged(_, left) => (bearing(them?) + left, None),
        };
        if goal.is_some_and(|to| to.distance(here) < ARRIVED_M) {
            return None;
        }
        let yaw = yaw + self.goes_round(me, dt);
        let left = Vec2::new(
            mind::turn(me.view[1], yaw),
            mind::turn(self.pitch, me.view[0]),
        );
        if matches!(self.to, Toward::Yaw(_)) && left.length() < DONE_DEGREES {
            return None;
        }
        let turn = (left * (EASES * dt).min(1.0)).clamp_length_max(FASTEST * dt);
        Some((turn, self.walks && left.x.abs() < FACES_DEGREES))
    }

    /// How far (degrees) a walk to a point turns aside, for a second after
    /// something has held it up for a while, once to the one side and then to
    /// the other.
    fn goes_round(&mut self, me: &sim::motion::MotionState, dt: f32) -> f32 {
        const SLOW_M_S: f32 = 1.0;
        const HELD_UP_S: f32 = 0.6;
        const ASIDE_S: f32 = 1.0;
        const ASIDE_DEGREES: f32 = 65.0;
        if !(self.walks && matches!(self.to, Toward::Point(_))) {
            return 0.0;
        }
        let [x, y, _] = sim::math::scale(me.velocity, collision::UNIT);
        if self.held < 0.0 {
            self.held = (self.held + dt).min(0.0);
            return ASIDE_DEGREES * self.side;
        }
        if Vec2::new(x, y).length() > SLOW_M_S {
            self.held = 0.0;
        } else if self.held + dt > HELD_UP_S {
            self.held = -ASIDE_S;
            self.side = -self.side;
        } else {
            self.held += dt;
        }
        0.0
    }
}

/// Where a body stands, in metres on the ground.
fn on_ground(body: &sim::motion::MotionState) -> Vec2 {
    let [x, y, _] = sim::math::scale(body.origin, collision::UNIT);
    Vec2::new(x, y)
}

/// The words as numbers, if they all are.
fn numbers<const N: usize>(words: [&str; N]) -> Option<[f32; N]> {
    let numbers = words.map(|word| word.parse::<f32>().unwrap_or(f32::NAN));
    numbers.iter().all(|n| n.is_finite()).then_some(numbers)
}

/// The nearest living one with `tag` to the player `me`.
fn nearest_tagged<'a>(
    snapshot: &'a Snapshot,
    objects: &sim::Instances,
    me: &sim::motion::MotionState,
    tag: &str,
) -> Option<(sim::motion::MotionState, &'a sim::EntityState)> {
    let apart = |them: &sim::motion::MotionState| {
        let d = sim::math::sub(them.origin, me.origin);
        sim::math::dot(d, d)
    };
    (snapshot.entities.iter())
        .filter(|e| crate::cast::is_tagged(e, objects, tag))
        .filter(|e| e.fighter.is_some_and(|f| f.alive()))
        .filter_map(|e| Some((e.player?, e)))
        .min_by(|(a, _), (b, _)| apart(a).total_cmp(&apart(b)))
}

fn look_toward(
    snapshot: &Snapshot,
    seat: sim::Seat,
    level: &sim::Level,
    at: &LookAt,
) -> Option<Vec2> {
    use sim::combat::mind;
    let me = snapshot.body(seat)?.player?;
    let turn = |pitch: f32, yaw: f32| {
        Vec2::new(mind::turn(me.view[1], yaw), mind::turn(pitch, me.view[0]))
    };
    let tag = match at {
        LookAt::Angles { yaw, pitch } => return Some(turn(*pitch, *yaw)),
        LookAt::Tagged(tag) => tag,
    };
    let objects = sim::Instances::in_snapshot(level, snapshot);
    let (them, entity) = nearest_tagged(snapshot, &objects, &me, tag)?;
    let chest = mind::chest_of(&them, sim::bulk_of(objects.of_entity(entity)));
    let (pitch, yaw) = mind::aim(mind::crosshair(&me), chest);
    Some(turn(pitch, yaw))
}

/// Scripted play keys, view turns, right-stick overrides, and `LookTurn`
/// takeover tracking. Lives in `game` so headless runs and camera turn easing
/// work in both real-time and Classic-only builds.
#[derive(Resource, Debug, Default)]
pub struct ScriptedPlayInput {
    held_by_script: [bool; SHELVES],
    was_by_script: [bool; SHELVES],
    wheel_by_script: f32,
    feat_by_script: bool,
    interaction_by_script: i8,
    slots_by_script: [bool; BAR.len()],
    slots_were: [bool; BAR.len()],
    fight_by_script: [bool; SCRIPTED_FIGHT.len()],
    fight_were: [bool; SCRIPTED_FIGHT.len()],
    look_by_script: Vec2,
    stick_by_script: Option<Vec2>,
    looked_by_script: f32,
    snap_taken: f32,
    look_at: Option<LookAt>,
    steer: Option<Steer>,
    keys_scripted: bool,
    /// Each item shelf's bar key, updated from the controlled body's action bar.
    pub shelf_keys: [Option<KeyAction>; SHELVES],
    /// Scripted mouse wheel notches consumed this frame, for `game_action_hud::pick_view`.
    pub wheel_this_frame: f32,
}

impl ScriptedPlayInput {
    pub fn stick_by_script(&self) -> Option<Vec2> {
        self.stick_by_script
    }

    pub fn keys_scripted(&self) -> bool {
        self.keys_scripted
    }

    pub fn take_keys(&mut self) {
        self.keys_scripted = true;
    }

    pub fn script(&mut self, words: &[&str]) -> bool {
        let on = |name: &str| {
            Some(match name {
                "medpac" => Shelf::Medpac,
                "stim" => Shelf::Stim,
                "shield" => Shelf::Shield,
                "grenade" => Shelf::Grenade,
                "launcher" => Shelf::Launcher,
                _ => return None,
            })
        };
        match words {
            ["key", "feat"] => self.feat_by_script = true,
            ["key", "interaction", "next"] => self.interaction_by_script = 1,
            ["key", "interaction", "previous"] => self.interaction_by_script = -1,
            ["key", verb @ ("hold" | "up"), "slot", number] => match number.parse::<usize>() {
                Ok(number) if (1..=BAR.len()).contains(&number) => {
                    self.slots_by_script[number - 1] = *verb == "hold";
                }
                _ => return false,
            },
            ["key", verb @ ("hold" | "up"), name] => {
                let fight = SCRIPTED_FIGHT.iter().position(|(word, _)| word == name);
                match (on(name), fight) {
                    (Some(shelf), _) => self.held_by_script[shelf as usize] = *verb == "hold",
                    (None, Some(fight)) => self.fight_by_script[fight] = *verb == "hold",
                    (None, None) => return false,
                }
            }
            ["walk", "off"] => self.steers(None),
            ["face", yaw, pitch] => match numbers([yaw, pitch]) {
                Some([yaw, pitch]) => self.steers(Some(Steer::new(Toward::Yaw(yaw), pitch, false))),
                None => return false,
            },
            ["walk", x, y, pitch] => match numbers([x, y, pitch]) {
                Some([x, y, pitch]) => {
                    let to = Toward::Point(Vec2::new(x, y));
                    self.steers(Some(Steer::new(to, pitch, true)));
                }
                None => return false,
            },
            [verb @ ("face" | "walk"), "to", tag, aside, pitch] => match numbers([aside, pitch]) {
                Some([aside, pitch]) => {
                    let to = Toward::Tagged(tag.to_string(), aside);
                    self.steers(Some(Steer::new(to, pitch, *verb == "walk")));
                }
                None => return false,
            },
            ["look", "at", tag] => self.look_at = Some(LookAt::Tagged(tag.to_string())),
            ["look", "to", yaw, pitch] => match numbers([yaw, pitch]) {
                Some([yaw, pitch]) => self.look_at = Some(LookAt::Angles { yaw, pitch }),
                None => return false,
            },
            ["look", right, down] => match numbers([right, down]) {
                Some(turn) => {
                    self.look_by_script += Vec2::from(turn);
                    self.looked_by_script += Vec2::from(turn).length();
                }
                None => return false,
            },
            ["stick", right, up] => match numbers([right, up]) {
                Some(stick) => {
                    let stick = Vec2::from(stick).clamp_length_max(1.0);
                    self.stick_by_script = (stick != Vec2::ZERO).then_some(stick);
                }
                None => return false,
            },
            ["wheel", notches] => match notches.parse::<f32>() {
                Ok(notches) => self.wheel_by_script -= notches,
                Err(_) => return false,
            },
            _ => return false,
        }
        self.keys_scripted = true;
        true
    }

    fn steers(&mut self, steer: Option<Steer>) {
        self.steer = steer;
        self.walks_by_script(false);
    }

    fn walks_by_script(&mut self, walks: bool) {
        let forward = (SCRIPTED_FIGHT.iter()).position(|(_, key)| *key == KeyAction::Forward);
        self.fight_by_script[forward.expect("it is in the list")] = walks;
    }

    pub fn apply_to(&mut self, actions: &mut Actions) -> f32 {
        let shelves = self.held_by_script.into_iter().zip(self.was_by_script);
        let slots = self.slots_by_script.into_iter().zip(self.slots_were);
        let kinds = self.shelf_keys.into_iter().zip(shelves);
        let bar = BAR.map(Some).into_iter().zip(slots);
        let fight = (SCRIPTED_FIGHT.map(|(_, key)| Some(key)).into_iter())
            .zip(self.fight_by_script.into_iter().zip(self.fight_were));
        for (key, (held, was)) in kinds.chain(bar).chain(fight) {
            if let Some(key) = key.filter(|_| held) {
                actions.set_held(key, true);
                if !was {
                    actions.set_pressed(key);
                }
            }
        }
        if std::mem::take(&mut self.feat_by_script) {
            actions.set_held(KeyAction::NextFeat, true);
            actions.set_pressed(KeyAction::NextFeat);
        }
        match std::mem::take(&mut self.interaction_by_script) {
            1 => actions.set_pressed(KeyAction::NextInteraction),
            -1 => actions.set_pressed(KeyAction::PreviousInteraction),
            _ => {}
        }
        self.was_by_script = self.held_by_script;
        self.slots_were = self.slots_by_script;
        self.fight_were = self.fight_by_script;
        actions.look += std::mem::take(&mut self.look_by_script);
        std::mem::take(&mut self.wheel_by_script)
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_scripted_play(
    actions: Option<ResMut<Actions>>,
    (replies, showing, ui): (
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::ui_view::Ui>>,
    ),
    (presented, own, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
    ),
    mut scripted: ResMut<ScriptedPlayInput>,
    (time, look_turn): (
        Res<Time<Real>>,
        Option<ResMut<crate::target_view::LookTurn>>,
    ),
    (motion, cursors, feel): (
        Option<Res<bevy::input::mouse::AccumulatedMouseMotion>>,
        Query<&bevy::window::CursorOptions, With<bevy::window::PrimaryWindow>>,
        Option<Res<crate::settings::MouseFeel>>,
    ),
) {
    let busy = crate::hud_api::input_busy(ui.as_deref(), replies.as_deref(), showing.as_deref());
    if let Some(at) = scripted.look_at.take() {
        let toward = (presented
            .as_deref()
            .zip(own.as_deref())
            .zip(swap.as_deref()))
        .and_then(|((presented, own), swap)| {
            look_toward(presented.0.current(), own.0, &swap.level, &at)
        });
        match toward {
            Some(turn) => scripted.look_by_script += turn,
            None => warn!(target: "console", "ui look: nothing to turn to for {at:?}"),
        }
    }
    if let Some(mut steer) = scripted.steer.clone()
        && let (Some(presented), Some(own), Some(swap)) =
            (presented.as_deref(), own.as_deref(), swap.as_deref())
        && let Some(me) = (presented.0.current().body(own.0)).and_then(|body| body.player)
    {
        let them = match &steer.to {
            Toward::Tagged(tag, _) => {
                let objects = sim::Instances::in_snapshot(&swap.level, presented.0.current());
                nearest_tagged(presented.0.current(), &objects, &me, tag)
                    .map(|(them, _)| on_ground(&them))
            }
            _ => None,
        };
        match steer.step(&me, them, time.delta_secs()) {
            Some((turn, walks)) => {
                scripted.look_by_script += turn;
                scripted.walks_by_script(walks);
                scripted.steer = Some(steer);
            }
            None => scripted.steers(None),
        }
    }
    if !busy
        && let (Some(presented), Some(own), Some(swap)) =
            (presented.as_deref(), own.as_deref(), swap.as_deref())
        && let Some((_, sheet)) = crate::cast::body_sheet(presented.0.current(), own.0, &swap.level)
    {
        scripted.shelf_keys = Shelf::ALL.map(|shelf| {
            sheet
                .bar
                .slot_of(sim::combat::bar::Content::Item(shelf))
                .map(|slot| BAR[slot])
        });
    }
    let Some(mut actions) = actions else {
        scripted.wheel_this_frame = 0.0;
        return;
    };
    scripted.wheel_this_frame = scripted.apply_to(&mut actions);
    let Some(mut look_turn) = look_turn else {
        return;
    };
    let dt_ms = time.delta_secs() * 1000.0;
    let mouse = crate::sim_host::mouse_look(
        motion.as_deref(),
        feel.as_deref(),
        crate::sim_host::grabbed(cursors.iter()),
    )
    .length();
    let looked = mouse + std::mem::take(&mut scripted.looked_by_script);
    let snapping = look_turn.0.is_some() || look_turn.1 > 0.0;
    scripted.snap_taken = if snapping {
        scripted.snap_taken + looked
    } else {
        0.0
    };
    let kept_moving = look_turn.0.is_some_and(|turning| turning.kept_moving);
    let taken_over = scripted.snap_taken > TAKES_OVER_DEGREES
        || actions.turn != Vec2::ZERO
        || (crate::camera_tune::moving(&actions, false) && !kept_moving);
    if busy || (taken_over && snapping) {
        look_turn.0 = None;
        look_turn.1 = 0.0;
        scripted.snap_taken = 0.0;
    } else {
        look_turn.1 = (look_turn.1 - dt_ms).max(0.0);
        if let Some(mut turning) = look_turn.0 {
            let before = crate::target_view::eased(turning.done_ms / turning.span_ms.max(1.0));
            turning.done_ms = (turning.done_ms + dt_ms).min(turning.span_ms);
            let after = crate::target_view::eased(turning.done_ms / turning.span_ms.max(1.0));
            actions.look += turning.total * (after - before);
            let done = turning.done_ms >= turning.span_ms;
            if done {
                look_turn.1 = crate::target_view::SNAP_AFTER_MS;
            }
            look_turn.0 = (!done).then_some(turning);
        }
    }
}

fn is_headless(headless: Option<Res<crate::scene::Headless>>) -> bool {
    headless.is_some_and(|h| h.0)
}

fn key_event(key_code: KeyCode, state: ButtonState) -> KeyboardInput {
    let logical_key = match key_code {
        KeyCode::Enter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        KeyCode::Space => Key::Space,
        KeyCode::Tab => Key::Tab,
        KeyCode::Backspace => Key::Backspace,
        _ => Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
    };
    KeyboardInput {
        key_code,
        logical_key,
        state,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    }
}

fn inject(
    mut queue: ResMut<ScriptedInputQueue>,
    mut mouse_buttons: MessageWriter<MouseButtonInput>,
    mut mouse_wheel: MessageWriter<MouseWheel>,
    mut keys: MessageWriter<KeyboardInput>,
) {
    for btn in queue.release_tap_buttons.drain(..) {
        mouse_buttons.write(MouseButtonInput {
            button: btn,
            state: ButtonState::Released,
            window: Entity::PLACEHOLDER,
        });
    }
    for (btn, state) in queue.pending_mouse.drain(..) {
        mouse_buttons.write(MouseButtonInput {
            button: btn,
            state,
            window: Entity::PLACEHOLDER,
        });
    }
    let tap_btns = std::mem::take(&mut queue.tap_buttons);
    for btn in tap_btns {
        mouse_buttons.write(MouseButtonInput {
            button: btn,
            state: ButtonState::Pressed,
            window: Entity::PLACEHOLDER,
        });
        queue.release_tap_buttons.push(btn);
    }

    for y in queue.pending_wheel.drain(..) {
        mouse_wheel.write(MouseWheel {
            unit: MouseScrollUnit::Line,
            x: 0.0,
            y,
            window: Entity::PLACEHOLDER,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
    }

    for key in queue.release_tap_keys.drain(..) {
        keys.write(key_event(key, ButtonState::Released));
    }
    for (key, state) in queue.pending_keys.drain(..) {
        keys.write(key_event(key, state));
    }
    let tap_keys = std::mem::take(&mut queue.tap_keys);
    for key in tap_keys {
        keys.write(key_event(key, ButtonState::Pressed));
        queue.release_tap_keys.push(key);
    }
}

fn resolve(
    mut pointer: ResMut<ScriptedPointer>,
    frame_size: Option<Res<crate::scene::FrameSize>>,
    last_cam: Option<Res<crate::view_mods::LastSceneCamera>>,
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    mut ui: Option<ResMut<crate::ui_view::Ui>>,
) {
    let (w, h) = frame_size
        .as_deref()
        .map_or((1280.0, 720.0), |fs| (fs.0 as f32, fs.1 as f32));
    pointer.window = [w, h];
    let Some(aim) = pointer.aim.clone() else {
        pointer.resolved = None;
        return;
    };
    pointer.resolved = match aim {
        PointerAim::Pixels(pt) => Some(pt),
        PointerAim::Hud(tag) => ui.as_deref_mut().and_then(|u| u.hud_control_centre(&tag)),
        PointerAim::Entity { tag, nth, height_m } => {
            let (Some(cam), Some(presented), Some(swap)) =
                (last_cam.as_deref(), presented.as_deref(), swap.as_deref())
            else {
                return;
            };
            let snap = presented.0.current();
            let instances = sim::Instances::in_snapshot(&swap.level, snap);
            let mut matched = snap.entities.iter().filter(|e| {
                instances.of_entity(e).is_some_and(|f| {
                    f.tag.eq_ignore_ascii_case(&tag) || f.template.eq_ignore_ascii_case(&tag)
                })
            });
            let Some(ent) = matched.nth(usize::from(nth)) else {
                pointer.resolved = None;
                return;
            };
            let lift = height_m.unwrap_or(1.1);
            let world_pt = [ent.position[0], ent.position[1], ent.position[2] + lift];
            let view_cam = session::view_rig::ViewCamera {
                pos: cam.pos,
                yaw_deg: cam.yaw,
                pitch_deg: cam.pitch,
                fov_deg: cam.fov,
                viewport: [w, h],
            };
            view_cam
                .project(world_pt)
                .filter(|p| p.flags & mod_abi::view::screen_flags::ON_SCREEN != 0)
                .map(|p| [p.x, p.y])
        }
    };
}

/// Parses `ui cursor …`, `ui mouse …`, or `ui keys …` request words.
/// Returns `true` if handled.
pub(crate) fn handle_ui_words(
    words: &[&str],
    pointer: &mut ScriptedPointer,
    queue: &mut ScriptedInputQueue,
    scripted_play: &mut ScriptedPlayInput,
) -> bool {
    match words {
        ["cursor", "off"] => {
            pointer.aim = None;
            pointer.resolved = None;
            true
        }
        ["cursor", "hud", tag] => {
            pointer.aim = Some(PointerAim::Hud((*tag).to_string()));
            true
        }
        ["cursor", "on", target, rest @ ..] => {
            let (tag, nth) = match target.split_once('@') {
                Some((t, n)) => (t.to_string(), n.parse::<u8>().unwrap_or(0)),
                None => ((*target).to_string(), 0),
            };
            let height_m = rest.first().and_then(|s| s.parse::<f32>().ok());
            pointer.aim = Some(PointerAim::Entity { tag, nth, height_m });
            true
        }
        ["cursor", x, y] => {
            if let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) {
                pointer.aim = Some(PointerAim::Pixels([x, y]));
                pointer.resolved = Some([x, y]);
            }
            true
        }
        ["mouse", verb @ ("tap" | "hold" | "up"), btn] => {
            let button = match *btn {
                "left" => MouseButton::Left,
                "right" => MouseButton::Right,
                "middle" => MouseButton::Middle,
                _ => return false,
            };
            match *verb {
                "tap" => queue.mouse_tap(button),
                "hold" => queue.mouse_hold(button),
                "up" => queue.mouse_up(button),
                _ => {}
            }
            true
        }
        ["mouse", "wheel", dir @ ("up" | "down"), rest @ ..] => {
            let count = rest
                .first()
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(1.0);
            let notches = if *dir == "up" { count } else { -count };
            queue.mouse_wheel(notches);
            true
        }
        ["keys", "up", "all"] => {
            queue.keys_up_all();
            true
        }
        ["keys", verb @ ("tap" | "hold" | "up"), key_names @ ..] if !key_names.is_empty() => {
            scripted_play.take_keys();
            for name in key_names {
                if let Some(code) = crate::settings::key_named(name) {
                    match *verb {
                        "tap" => queue.key_tap(code),
                        "hold" => queue.key_hold(code),
                        "up" => queue.key_up(code),
                        _ => {}
                    }
                } else {
                    warn!(target: "console", "ui keys: unknown key `{name}`");
                }
            }
            true
        }
        _ => false,
    }
}
