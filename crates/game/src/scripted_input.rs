//! Scripted mouse cursor, mouse button/wheel, keyboard and pad input for
//! headless runs and Golden KOTOR Scenarios (`ui cursor`, `ui mouse`,
//! `ui keys`, `ui padbutton`, `ui padstick`).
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
    /// The pad the commands play with (`ui padbutton`), plugged in on the
    /// first frame one is asked for. Its buttons and sticks go through
    /// bevy's own gamepad input, so play reads them as a real pad's.
    pad: Option<Entity>,
    /// Pending pad changes to send once the pad is plugged in.
    pending_pad: Vec<bevy::input::gamepad::RawGamepadEvent>,
    /// Pad buttons tapped (`ui padbutton tap`), let go the frame after they
    /// go down.
    tap_pad: Vec<GamepadButton>,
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

    /// A pad button pushed to `value` (0 up, 1 down) on the next frame.
    pub fn pad_button(&mut self, button: GamepadButton, value: f32) {
        use bevy::input::gamepad::{RawGamepadButtonChangedEvent, RawGamepadEvent};
        self.pending_pad
            .push(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(
                Entity::PLACEHOLDER,
                button,
                value,
            )));
    }

    /// A pad stick axis pushed to `value` (-1 to 1) on the next frame.
    pub fn pad_axis(&mut self, axis: GamepadAxis, value: f32) {
        use bevy::input::gamepad::{RawGamepadAxisChangedEvent, RawGamepadEvent};
        self.pending_pad
            .push(RawGamepadEvent::Axis(RawGamepadAxisChangedEvent::new(
                Entity::PLACEHOLDER,
                axis,
                value,
            )));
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
    let apart = |them: &sim::motion::MotionState| {
        let d = sim::math::sub(them.origin, me.origin);
        sim::math::dot(d, d)
    };
    let (them, entity) = (snapshot.entities.iter())
        .filter(|e| crate::cast::is_tagged(e, &objects, tag))
        .filter(|e| e.fighter.is_some_and(|f| f.alive()))
        .filter_map(|e| Some((e.player?, e)))
        .min_by(|(a, _), (b, _)| apart(a).total_cmp(&apart(b)))?;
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
            ["look", "at", tag] => self.look_at = Some(LookAt::Tagged(tag.to_string())),
            ["look", "to", yaw, pitch] => match (yaw.parse::<f32>(), pitch.parse::<f32>()) {
                (Ok(yaw), Ok(pitch)) if yaw.is_finite() && pitch.is_finite() => {
                    self.look_at = Some(LookAt::Angles { yaw, pitch });
                }
                _ => return false,
            },
            ["look", right, down] => match (right.parse::<f32>(), down.parse::<f32>()) {
                (Ok(right), Ok(down)) if right.is_finite() && down.is_finite() => {
                    self.look_by_script += Vec2::new(right, down);
                    self.looked_by_script += Vec2::new(right, down).length();
                }
                _ => return false,
            },
            ["stick", right, up] => match (right.parse::<f32>(), up.parse::<f32>()) {
                (Ok(right), Ok(up)) if right.is_finite() && up.is_finite() => {
                    let stick = Vec2::new(right, up).clamp_length_max(1.0);
                    self.stick_by_script = (stick != Vec2::ZERO).then_some(stick);
                }
                _ => return false,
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
    (mut commands, mut plugged, mut raw_pad): (
        Commands,
        MessageWriter<bevy::input::gamepad::GamepadConnectionEvent>,
        MessageWriter<bevy::input::gamepad::RawGamepadEvent>,
    ),
) {
    inject_pad(&mut queue, &mut commands, &mut plugged, &mut raw_pad);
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

/// Plugs the scripted pad in on the first frame a change is asked of it,
/// and sends its changes from the next frame, once bevy has made it a
/// `Gamepad`.
fn inject_pad(
    queue: &mut ScriptedInputQueue,
    commands: &mut Commands,
    plugged: &mut MessageWriter<bevy::input::gamepad::GamepadConnectionEvent>,
    raw_pad: &mut MessageWriter<bevy::input::gamepad::RawGamepadEvent>,
) {
    use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent, RawGamepadEvent};
    if queue.pending_pad.is_empty() {
        return;
    }
    let Some(pad) = queue.pad else {
        let pad = commands.spawn_empty().id();
        plugged.write(GamepadConnectionEvent::new(
            pad,
            GamepadConnection::Connected {
                name: "scripted".into(),
                vendor_id: None,
                product_id: None,
            },
        ));
        queue.pad = Some(pad);
        return;
    };
    let pending = std::mem::take(&mut queue.pending_pad);
    // A tap's button goes down with this frame's changes and up the next.
    for button in std::mem::take(&mut queue.tap_pad) {
        queue.pad_button(button, 0.0);
    }
    for event in pending {
        raw_pad.write(match event {
            RawGamepadEvent::Button(mut change) => {
                change.gamepad = pad;
                RawGamepadEvent::Button(change)
            }
            RawGamepadEvent::Axis(mut change) => {
                change.gamepad = pad;
                RawGamepadEvent::Axis(change)
            }
            other => other,
        });
    }
}

/// The pad button a command names: its settings name (`RightTrigger`,
/// `South`) or the bumper, trigger and face names `LB`, `RB`, `LT`, `RT`,
/// `A`, `B`, `X`, `Y`, `LS`, `RS`.
fn pad_button_named(name: &str) -> Option<GamepadButton> {
    use GamepadButton::*;
    Some(match name {
        "LB" => LeftTrigger,
        "RB" => RightTrigger,
        "LT" => LeftTrigger2,
        "RT" => RightTrigger2,
        "A" => South,
        "B" => East,
        "X" => West,
        "Y" => North,
        "LS" => LeftThumb,
        "RS" => RightThumb,
        _ => {
            crate::pad::Chord::named(name)
                .filter(|chord| chord.modifier.is_none() && !chord.held)?
                .button
        }
    })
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

/// Parses `ui cursor …`, `ui mouse …`, `ui keys …`, `ui padbutton
/// hold|up|tap BUTTON…` (a pad's buttons, `pad_button_named`) or `ui
/// padstick left|right X Y` (a pad's stick, each -1 to 1, y up) request
/// words. Returns `true` if handled.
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
        ["padbutton", verb @ ("tap" | "hold" | "up"), names @ ..] if !names.is_empty() => {
            scripted_play.take_keys();
            for name in names {
                let Some(button) = pad_button_named(name) else {
                    warn!(target: "console", "ui padbutton: unknown button `{name}`");
                    continue;
                };
                match *verb {
                    "hold" => queue.pad_button(button, 1.0),
                    "up" => queue.pad_button(button, 0.0),
                    _ => {
                        queue.pad_button(button, 1.0);
                        queue.tap_pad.push(button);
                    }
                }
            }
            true
        }
        ["padstick", side @ ("left" | "right"), x, y] => {
            let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) else {
                return false;
            };
            scripted_play.take_keys();
            let (x_axis, y_axis) = if *side == "left" {
                (GamepadAxis::LeftStickX, GamepadAxis::LeftStickY)
            } else {
                (GamepadAxis::RightStickX, GamepadAxis::RightStickY)
            };
            queue.pad_axis(x_axis, x.clamp(-1.0, 1.0));
            queue.pad_axis(y_axis, y.clamp(-1.0, 1.0));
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
