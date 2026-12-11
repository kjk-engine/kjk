//! Scripted mouse cursor, mouse button/wheel, and keyboard input for headless
//! runs and Golden KOTOR Scenarios (`ui cursor`, `ui mouse`, `ui keys`).
//!
//! Zero overhead in windowed play: `inject` runs only when `Headless(true)`.

use std::collections::{BTreeSet, HashSet};

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;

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
            .add_systems(
                PreUpdate,
                inject.before(bevy::input::InputSystems).run_if(is_headless),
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
    picking: &mut crate::pick_view::Picking,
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
            picking.take_keys();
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
