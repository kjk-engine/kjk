//! The graphics menu's second performance guard
//! (https://github.com/kjk-engine/roadmap/issues/27). While the menu is
//! docked beside the world, the game times the frames that draw the world.
//! When a change the main character's player makes in the menu leaves those
//! frames at least twice as long as before, the game asks "Keep these
//! settings?" (`ui::screens::graphics::KeepSettings`) and counts 15 seconds
//! down. Keep keeps the change. Undo, Back or the end of the countdown puts
//! back the settings that change touched, and nothing else, and the menu
//! then says the change went back.

use std::collections::BTreeMap;

use bevy::prelude::*;
use ui::intent::Intent;
use ui::screens::graphics::{KEEP_SETTINGS, keys};

use crate::ui_view::{Ui, UiIntents, world_docked};

/// How many times longer a frame that draws the world must take after a
/// change than before it for the game to ask.
const SLOWER: f32 = 2.0;
/// The seconds after a change before its frames are timed, while the
/// shaders it needs are built.
const SETTLE: f32 = 1.0;
/// How many frames that draw the world are timed before a change, and after.
const FRAMES: usize = 12;
/// The seconds the box waits for an answer.
const ASK_FOR: f32 = 15.0;

pub struct GraphicsGuardPlugin;

impl Plugin for GraphicsGuardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Guard>().add_systems(
            Update,
            guard
                .after(crate::ui_view::Stepped)
                .before(crate::settings::apply),
        );
    }
}

#[derive(Resource, Default)]
struct Guard {
    /// The last frame drew the world beside the docked menu.
    drew: bool,
    /// The times of the last frames that drew the world, in seconds,
    /// before any change being judged.
    usual: Vec<f32>,
    change: Option<Change>,
    /// The seconds left to answer, while the box asks.
    asking: Option<f32>,
}

/// A change being judged.
struct Change {
    /// Each setting the change touched, with its value before.
    before: BTreeMap<String, String>,
    since: f32,
    times: Vec<f32>,
}

/// The middle of `times`.
fn median(times: &[f32]) -> f32 {
    let mut sorted = times.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

fn guard(
    time: Res<Time<Real>>,
    ui: Option<ResMut<Ui>>,
    mut intents: ResMut<UiIntents>,
    mut guard: ResMut<Guard>,
    cameras: Query<&Camera, crate::lifecycle_view::SceneCamera>,
) {
    let Some(mut ui) = ui else {
        return;
    };
    let guard = &mut *guard;
    let docked = world_docked(&ui) || ui.stack.has(KEEP_SETTINGS);
    let dt = time.delta_secs();
    let mut answer = None;
    let mut changed = BTreeMap::new();
    intents.0.retain(|intent| match intent {
        Intent::KeepGraphics(keep) => {
            answer = Some(*keep);
            false
        }
        Intent::Setting(key, _) if keys().any(|known| known == key) => {
            let before = ui.vm.settings.get(key).cloned().unwrap_or_else(String::new);
            changed.entry(key.clone()).or_insert(before);
            true
        }
        _ => true,
    });
    if !docked {
        *guard = Guard::default();
        if ui.vm.graphics_reverted {
            ui.vm.graphics_reverted = false;
        }
        return;
    }
    if let Some(left) = guard.asking.as_mut() {
        *left -= dt;
        let closed = !ui.stack.has(KEEP_SETTINGS) && answer.is_none();
        let undo = answer == Some(false) || closed || *left <= 0.0;
        if answer == Some(true) || undo {
            if undo && let Some(change) = guard.change.take() {
                intents.0.extend(
                    change
                        .before
                        .into_iter()
                        .map(|(key, value)| Intent::Setting(key, value)),
                );
                ui.vm.graphics_reverted = true;
            }
            guard.asking = None;
            guard.change = None;
            guard.usual.clear();
        }
    } else if !changed.is_empty() {
        ui.vm.graphics_reverted = false;
        let change = guard.change.get_or_insert_with(|| Change {
            before: BTreeMap::new(),
            since: 0.0,
            times: Vec::new(),
        });
        for (key, before) in changed {
            change.before.entry(key).or_insert(before);
        }
        change.since = 0.0;
        change.times.clear();
    }
    // The time of the last frame, when it drew the world.
    let timed = guard.drew.then_some(dt);
    guard.drew = cameras.iter().any(|camera| camera.is_active);
    if guard.asking.is_none()
        && let Some(time) = timed
    {
        match guard.change.as_mut() {
            Some(change) => {
                change.since += dt;
                if change.since >= SETTLE {
                    change.times.push(time);
                }
            }
            None => {
                guard.usual.push(time);
                let over = guard.usual.len().saturating_sub(FRAMES);
                guard.usual.drain(..over);
            }
        }
    } else if let Some(change) = guard.change.as_mut() {
        change.since += dt;
    }
    if guard.asking.is_none()
        && let Some(change) = guard.change.as_ref()
        && change.times.len() >= FRAMES
    {
        let slow = guard.usual.len() >= FRAMES / 2
            && median(&change.times) >= SLOWER * median(&guard.usual);
        if slow {
            guard.asking = Some(ASK_FOR);
        } else {
            guard.usual = change.times.clone();
            guard.change = None;
        }
    }
    if ui.vm.keep_graphics != guard.asking {
        ui.vm.keep_graphics = guard.asking;
    }
    let asking = guard.asking.is_some();
    if asking != ui.stack.has(KEEP_SETTINGS) {
        let ui = &mut *ui;
        ui.stack.sync(KEEP_SETTINGS, asking, &ui.vm);
    }
}
