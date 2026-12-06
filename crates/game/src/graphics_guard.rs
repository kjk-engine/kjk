//! The graphics menu's second performance guard
//! (https://github.com/kjk-engine/roadmap/issues/27). While the menu is
//! docked beside the world, the game times the frames that draw the world.
//! When a change the main character's player makes in the menu leaves those
//! frames at least twice as long as before, the game asks "Keep these
//! settings?" (`ui::screens::graphics::KeepSettings`) and counts 15 seconds
//! down. Keep keeps the change. Undo, Back or the end of the countdown puts
//! back the settings that change touched, and nothing else, and the menu
//! then says the change went back.
//!
//! The guard times the world in a few bounded stretches, during which the
//! world is drawn in every frame and the menu runs at the world's frame
//! rate. The first stretch starts when the menu opens. Another starts 1
//! second after each change, once the change's shaders had time to build.
//! Each stretch ends after 30 frames or after 0.75 seconds of timed
//! frames, whichever comes first, and it times at least 5 frames. With a
//! world frame of 50 ms, a stretch lasts 0.75 seconds. With one of 150 ms,
//! it lasts 5 frames, which is also 0.75 seconds. While the box asks, no
//! frame is timed, and the world is drawn as at rest (`ui_view::rest_scene`),
//! so the menu and its countdown run at the display's rate.

use std::collections::BTreeMap;

use bevy::prelude::*;
use ui::intent::Intent;
use ui::screens::graphics::{KEEP_SETTINGS, keys};

use crate::ui_view::{Ui, UiIntents, world_docked};

/// How many times longer a frame that draws the world must take after a
/// change than before it for the game to ask. `KJK_KEEP_ASK_AT` sets
/// another, for a test run on a machine no setting slows down.
const SLOWER: f32 = 2.0;

fn slower() -> f32 {
    std::env::var("KJK_KEEP_ASK_AT")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|at| *at > 0.0)
        .unwrap_or(SLOWER)
}
/// The seconds after a change before its frames are timed, while the
/// shaders it needs are built.
const SETTLE: f32 = 1.0;
/// The most frames that draw the world that are timed before a change, and
/// after it.
const FRAMES: usize = 30;
/// The seconds of timed frames after which the timing stops before
/// `FRAMES`, so that a slow world holds the menu back for no longer.
const TIME_FOR: f32 = 0.75;
/// The fewest frames timed, however slow each of them is.
const LEAST_FRAMES: usize = 5;
/// The seconds the box waits for an answer.
const ASK_FOR: f32 = 15.0;

pub struct GraphicsGuardPlugin;

impl Plugin for GraphicsGuardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Guard>()
            .init_resource::<Measuring>()
            .add_systems(
                Update,
                guard
                    .after(crate::ui_view::Stepped)
                    .before(crate::settings::apply),
            );
        if let Some(slow) = world_slow() {
            app.insert_resource(slow).add_systems(Last, slow_world);
        }
    }
}

/// `KJK_WORLD_SLOW_MS` makes every frame that draws the world take that
/// many more milliseconds, for a test of the menu beside a world that
/// draws slowly on a machine where it does not. A second number after a
/// colon, as in `50:150`, is the delay once a setting changed in the menu,
/// so that the change is the slow one. While the menu is docked, the run
/// logs the time of every frame.
fn world_slow() -> Option<WorldSlow> {
    let value = std::env::var("KJK_WORLD_SLOW_MS").ok()?;
    let ms = |text: &str| -> Option<std::time::Duration> {
        let ms = text.trim().parse::<f32>().ok()?;
        Some(std::time::Duration::from_secs_f32(ms.max(0.0) / 1000.0))
    };
    let (before, after) = match value.split_once(':') {
        Some((before, after)) => (ms(before)?, ms(after)?),
        None => (ms(&value)?, ms(&value)?),
    };
    Some(WorldSlow {
        before,
        after,
        revision: None,
    })
}

#[derive(Resource)]
struct WorldSlow {
    before: std::time::Duration,
    after: std::time::Duration,
    /// The settings' revision when the menu first docked.
    revision: Option<u32>,
}

fn slow_world(
    mut slow: ResMut<WorldSlow>,
    ui: Option<Res<Ui>>,
    cameras: Query<&Camera, crate::lifecycle_view::SceneCamera>,
    (mut drew, mut last): (Local<bool>, Local<Option<std::time::Instant>>),
) {
    // The main loop's own clock: `Time<Real>` takes its instants from the
    // render thread, so its frames do not match the main loop's one to one.
    let now = std::time::Instant::now();
    let took = last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32());
    let docked = ui
        .as_ref()
        .is_some_and(|ui| world_docked(ui) || ui.stack.has(KEEP_SETTINGS));
    if docked && let Some(ui) = &ui {
        slow.revision.get_or_insert(ui.settings_revision);
    }
    let changed = ui
        .as_ref()
        .zip(slow.revision)
        .is_some_and(|(ui, revision)| ui.settings_revision != revision);
    if docked {
        info!(
            target: "menu_frames",
            "frame {:.1} ms{}",
            took * 1000.0,
            if *drew { " world" } else { "" }
        );
    }
    *drew = cameras.iter().any(|camera| camera.is_active);
    if *drew {
        std::thread::sleep(if changed { slow.after } else { slow.before });
    }
}

/// What the guard needs of the world behind the menu (`ui_view::rest_scene`).
#[derive(Resource, Default, PartialEq)]
pub(crate) struct Measuring {
    /// The guard is timing the world, which is then drawn in every frame.
    /// Drawn only a few frames at a time, the world's frames would queue on
    /// the GPU and never hold the next frame back, so their times would
    /// not show what the world costs.
    pub timing: bool,
    /// A change waits for its shaders to build before it is timed. The
    /// world is then drawn at least twice a second, so that the shaders a
    /// frame asks for only once others are built are asked for too.
    pub settling: bool,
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

/// Whether `times` are enough to judge by: `FRAMES` of them, or
/// `TIME_FOR` seconds of at least `LEAST_FRAMES`.
fn enough(times: &[f32]) -> bool {
    times.len() >= FRAMES || times.len() >= LEAST_FRAMES && times.iter().sum::<f32>() >= TIME_FOR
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
    mut measuring: ResMut<Measuring>,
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
        measuring.set_if_neq(Measuring::default());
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
            None if !enough(&guard.usual) => {
                guard.usual.push(time);
            }
            None => {}
        }
    } else if let Some(change) = guard.change.as_mut() {
        change.since += dt;
    }
    if guard.asking.is_none()
        && let Some(change) = guard.change.as_ref()
        && enough(&change.times)
    {
        let (before, after) = (median(&guard.usual), median(&change.times));
        let slow = guard.usual.len() >= LEAST_FRAMES && after >= slower() * before;
        info!(
            target: "graphics_guard",
            "a frame drawing the world took {:.1} ms before the change and {:.1} ms after it{}",
            before * 1000.0,
            after * 1000.0,
            if slow { ": asking to keep it" } else { "" }
        );
        if slow {
            guard.asking = Some(ASK_FOR);
        } else {
            guard.usual = change.times.clone();
            guard.change = None;
        }
    }
    let settled = guard.change.as_ref().map(|change| change.since >= SETTLE);
    measuring.set_if_neq(Measuring {
        timing: guard.asking.is_none() && settled.unwrap_or(!enough(&guard.usual)),
        settling: guard.asking.is_none() && settled == Some(false),
    });
    if ui.vm.keep_graphics != guard.asking {
        ui.vm.keep_graphics = guard.asking;
    }
    let asking = guard.asking.is_some();
    if asking != ui.stack.has(KEEP_SETTINGS) {
        let ui = &mut *ui;
        ui.stack.sync(KEEP_SETTINGS, asking, &ui.vm);
    }
}
