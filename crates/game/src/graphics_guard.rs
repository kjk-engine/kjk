//! The "Keep these settings?" guard of the graphics menu
//! (https://github.com/kjk-engine/roadmap/issues/27). The menu's other
//! guard rests the world beside it when a frame that draws the world is
//! too slow for it to be drawn on every frame (`ui_view::rest_scene`).
//! While the menu is docked beside the world, the game times the frames
//! that draw the world. When a change the player makes in the menu leaves
//! those frames at least twice as long as when the menu opened, the game asks
//! "Keep these settings?" (`ui::screens::keep_settings::KeepSettings`) and
//! counts `ASK_FOR` seconds down. Keep keeps the change. Undo, Back or the
//! end of the countdown puts back every graphics setting as it was before
//! the change, the settings a preset or Defaults bundles too, and the menu
//! then says the change went back. The game closing while the box asks
//! undoes the change too. While the box asks, the settings file notes what
//! Undo puts back (`settings::UNDO_ON_START`), so the next start after a
//! game killed during the countdown puts it back.
//!
//! Apply on the Display tab asks at once whenever it changes the window
//! mode or the resolution, on the datapad and on the page alike, since a
//! mode the display cannot show can leave the window black.
//!
//! The guard times the world in a few bounded stretches, during which the
//! world is drawn in every frame. While the world is live, these are
//! ordinary frames. While it rests, the menu runs at the world's frame rate
//! during a stretch. The first stretch starts when the menu opens. Another
//! starts 1 second after each change, once the change's shaders had time to
//! build.
//! While FSR starts, the game draws with TAA, so the stretch then starts 1
//! second after FSR is ready.
//! Each stretch ends after 30 frames or after 0.75 seconds of timed
//! frames, whichever comes first, and it times at least 5 frames. With a
//! world frame of 50 ms, a stretch lasts 0.75 seconds. With one of 150 ms,
//! it lasts 5 frames, which is also 0.75 seconds. While the box asks, no
//! frame is timed. The world is then live or rests as its frames' time
//! says (`ui_view::rest_scene`), so a resting world leaves the menu and its
//! countdown at the display's rate.

use std::collections::BTreeMap;

use bevy::prelude::*;
use ui::intent::Intent;
use ui::screens::graphics::keys;
use ui::screens::keep_settings::KEEP_SETTINGS;
use ui::vm::ViewModel;

use crate::ui_view::{Ui, UiIntents, world_docked};

/// How many times longer a frame that draws the world must take after a
/// change than before it for the game to ask. In a build with the probes,
/// `KJK_KEEP_ASK_AT` sets another, for a test run on a machine no setting
/// slows down. A release build has no probes, so it never reads it.
const SLOWER: f32 = 2.0;

fn slower() -> f32 {
    #[cfg(feature = "probes")]
    if let Some(at) = std::env::var("KJK_KEEP_ASK_AT")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|at| *at > 0.0)
    {
        return at;
    }
    SLOWER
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
pub const ASK_FOR: f32 = 15.0;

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
            )
            .add_systems(Last, undo_at_exit);
        #[cfg(feature = "probes")]
        if let Some(slow) = world_slow() {
            app.insert_resource(slow).add_systems(Last, slow_world);
        }
    }
}

/// In a build with the probes, `KJK_WORLD_SLOW_MS` makes every frame that
/// draws the world take that many more milliseconds, menu or not, for a
/// test of the menu beside a world that draws slowly on a machine where it
/// does not. A second number after a
/// colon, as in `50:150`, is the delay once a setting changed in the menu,
/// so that the change is the slow one. While the menu is docked, the run
/// logs the time of every frame.
#[cfg(feature = "probes")]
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

#[cfg(feature = "probes")]
#[derive(Resource)]
struct WorldSlow {
    before: std::time::Duration,
    after: std::time::Duration,
    /// The settings' revision when the menu first docked.
    revision: Option<u32>,
}

#[cfg(feature = "probes")]
fn slow_world(
    mut slow: ResMut<WorldSlow>,
    ui: Option<Res<Ui>>,
    cameras: Query<&Camera, crate::lifecycle_view::SceneCamera>,
    (mut drew, mut last): (Local<bool>, Local<Option<std::time::Instant>>),
) {
    // The main loop's own clock is read here. `Time<Real>` takes its
    // instants from the render thread, so its frames do not match the main
    // loop's one to one.
    let now = std::time::Instant::now();
    let took = last
        .replace(now)
        .map_or(0.0, |last| (now - last).as_secs_f32());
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
#[derive(Resource, Clone, Default, PartialEq)]
pub(crate) struct Measuring {
    /// The guard is timing the world, which is then drawn in every frame,
    /// even while it rests. Drawn only a few frames at a time, the world's
    /// frames would queue on the GPU and never hold the next frame back, so
    /// their times would not show what the world costs.
    pub timing: bool,
    /// A change waits for its shaders to build before it is timed. A
    /// resting world is then drawn at least twice a second, so that the
    /// shaders a frame asks for only once others are built are asked for
    /// too.
    pub settling: bool,
}

#[derive(Resource, Default)]
struct Guard {
    /// The last frame drew the world beside the docked menu.
    drew_last: bool,
    /// The times of the last frames that drew the world, in seconds,
    /// before any change being judged.
    usual: Vec<f32>,
    change: Option<Change>,
    /// The seconds left to answer, while the box asks.
    asking: Option<f32>,
    /// The box asks about a new window mode or resolution, which it does on
    /// the page too.
    display: bool,
}

/// A change being judged.
struct Change {
    /// Every setting of the graphics menu as it was before the change. A
    /// preset or Defaults changes settings the menu did not send.
    before: BTreeMap<String, String>,
    since: f32,
    times: Vec<f32>,
}

/// The graphics menu's screen.
const GRAPHICS: &str = "options_graphics";

/// The start of the names of the graphics menu's tabs, as Defaults resets
/// them (`settings::page_keys`).
const GRAPHICS_PAGES: &str = "options_graphics_";

/// The settings Apply changes on the Display tab. The box asks about every
/// new value, on every view of the menu.
const WINDOW_KEYS: [&str; 2] = ["display.mode", "display.size"];

/// The graphics menu's rows that change how often frames are drawn, or
/// nothing that costs a frame. While a menu is open, frames are held to at
/// most 60 a second (`crate::display::paced_rate`), so a limit of 30 doubles a
/// frame's time without the world costing more to draw.
const NOT_JUDGED: [&str; 4] = [
    "display.frame_limit",
    "display.vsync",
    "display.overlay_key",
    "display.gamma",
];

/// Whether setting `key` to `value` changes a graphics setting: one of the
/// graphics menu's rows, or Defaults on one of its tabs.
pub fn is_graphics_change(key: &str, value: &str) -> bool {
    !NOT_JUDGED.contains(&key) && keys().any(|known| known == key)
        || key == "reset" && value.starts_with(GRAPHICS_PAGES)
}

/// Whether setting `key` changes how often frames are drawn, after which
/// the frames timed before the change no longer compare.
fn is_pacing_change(key: &str) -> bool {
    matches!(
        key,
        "display.frame_limit" | "display.vsync" | "display.frame_gen"
    )
}

/// Every setting of the graphics menu as `settings` holds it.
fn graphics_values(settings: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    keys()
        .map(|key| {
            (
                key.to_string(),
                settings.get(key).cloned().unwrap_or_else(String::new),
            )
        })
        .collect()
}

/// Every setting of the graphics menu as `vm` holds it, with the window's
/// mode and size as the window has them. A default size of "" leaves the
/// window as it is when put back, and a window resized by hand differs
/// from its setting, so Undo puts back the size the window had.
fn graphics_values_shown(vm: &ViewModel) -> BTreeMap<String, String> {
    let mut values = graphics_values(&vm.settings);
    if let Some(now) = vm.displays.iter().find(|choice| choice.current) {
        values.insert("display.mode".into(), now.mode.clone());
        values.insert("display.size".into(), now.size.clone());
    }
    values
}

/// The values of `before` that `now` has changed, as `settings::RESTORE`
/// takes them, or None when `now` changed none.
fn put_back(before: BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Option<String> {
    let back: BTreeMap<String, String> = before
        .into_iter()
        .filter(|(key, value)| now.get(key).is_some_and(|now| now != value))
        .collect();
    (!back.is_empty()).then(|| serde_json::to_string(&back).expect("strings serialize"))
}

/// The note `settings::UNDO_ON_START` holds while the box asks: for each
/// setting of `before` that `now` has changed, the value to put back and
/// the value the box asks about.
fn undo_note(before: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Option<String> {
    let note: BTreeMap<&String, (&String, &String)> = before
        .iter()
        .filter_map(|(key, value)| Some((key, (value, now.get(key).filter(|now| *now != value)?))))
        .collect();
    (!note.is_empty()).then(|| serde_json::to_string(&note).expect("strings serialize"))
}

/// The setting that puts back `before`, for each one that `now` has
/// changed. They are set as they were, all at once, so that a preset put
/// back does not bundle its settings over the others put back.
pub fn undone(before: BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Option<Intent> {
    put_back(before, now).map(|values| Intent::Setting(crate::settings::RESTORE.into(), values))
}

/// Each setting of `before` that `back` does not hold as it was, with the
/// value it holds instead, for a check that Undo put everything back.
pub fn not_put_back(
    before: &BTreeMap<String, String>,
    back: &BTreeMap<String, String>,
) -> Vec<String> {
    before
        .iter()
        .filter(|(key, value)| back.get(*key) != Some(*value))
        .map(|(key, value)| format!("{key} {value:?} -> {:?}", back.get(key)))
        .collect()
}

/// The setting that clears the settings file's note of what the box's Undo
/// puts back (`settings::UNDO_ON_START`).
fn forget_undo() -> Intent {
    Intent::Setting(crate::settings::UNDO_ON_START.into(), String::new())
}

fn undo_change(guard: &Guard, settings: &mut crate::settings::Settings) {
    if guard.asking.is_none() {
        return;
    }
    let Some(change) = guard.change.as_ref() else {
        return;
    };
    if let Some(values) = put_back(change.before.clone(), &settings.values_shown()) {
        settings.apply(crate::settings::RESTORE, &values);
    }
    settings.apply(crate::settings::UNDO_ON_START, "");
}

/// Reverts any unsettled graphics trial and resets the guard when returning
/// to the main menu in-process.
pub(crate) fn undo_pending(world: &mut World) {
    let guard = world
        .get_resource_mut::<Guard>()
        .map(|mut guard| std::mem::take(&mut *guard));
    if let (Some(guard), Some(mut settings)) =
        (guard, world.get_resource_mut::<crate::settings::Settings>())
    {
        undo_change(&guard, &mut settings);
    }
    if let Some(mut measuring) = world.get_resource_mut::<Measuring>() {
        *measuring = Measuring::default();
    }
}

/// The game stopping while the box asks undoes the change, as Undo does.
fn undo_at_exit(
    mut exits: MessageReader<AppExit>,
    guard: Res<Guard>,
    settings: Option<ResMut<crate::settings::Settings>>,
) {
    if exits.read().count() == 0 {
        return;
    }
    if let Some(mut settings) = settings {
        undo_change(&guard, &mut settings);
    }
}

/// Whether `times` are enough to judge by: `FRAMES` of them, or
/// `TIME_FOR` seconds of at least `LEAST_FRAMES`.
fn enough(times: &[f32]) -> bool {
    times.len() >= FRAMES || times.len() >= LEAST_FRAMES && times.iter().sum::<f32>() >= TIME_FOR
}

/// The middle of `times`, or 0 for none.
pub(crate) fn median(times: &[f32]) -> f32 {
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
    temporal: Option<Res<crate::temporal::Temporal>>,
) {
    let Some(mut ui) = ui else {
        return;
    };
    // FSR draws with TAA while it starts, which can take seconds, so the
    // frames are timed once FSR draws them.
    let fsr_starting = temporal.is_some_and(|temporal| temporal.fsr_starting.is_some());
    let guard = &mut *guard;
    let docked = world_docked(&ui) && ui.stack.has(GRAPHICS);
    let dt = time.delta_secs();
    let mut answer = None;
    let mut changed = false;
    let mut paced = false;
    let mut window_to = BTreeMap::new();
    let shown = graphics_values_shown(&ui.vm);
    intents.0.retain(|intent| match intent {
        Intent::KeepGraphics(keep) => {
            answer = Some(*keep);
            false
        }
        Intent::Setting(key, value) => {
            changed |= is_graphics_change(key, value);
            paced |= is_pacing_change(key);
            if WINDOW_KEYS.contains(&key.as_str()) && shown.get(key) != Some(value) {
                window_to.insert(key.clone(), value.clone());
            }
            true
        }
        _ => true,
    });
    // The box opens at the end of this frame, so it is not yet open to be
    // answered or closed.
    let just_asked = !window_to.is_empty() && guard.asking.is_none() && ui.stack.has(GRAPHICS);
    if just_asked {
        // A change still being judged goes back with the window too.
        let mut before = guard
            .change
            .take()
            .map_or_else(|| shown.clone(), |change| change.before);
        for key in WINDOW_KEYS {
            before.insert(key.into(), shown[key].clone());
        }
        let mut after = shown;
        after.extend(window_to);
        if let Some(note) = undo_note(&before, &after) {
            intents
                .0
                .push(Intent::Setting(crate::settings::UNDO_ON_START.into(), note));
        }
        guard.change = Some(Change {
            before,
            since: 0.0,
            times: Vec::new(),
        });
        guard.asking = Some(ASK_FOR);
        guard.display = true;
        ui.vm.graphics_reverted = false;
        ui.vm.keep_display = true;
        changed = false;
    }
    if !docked && !guard.display {
        // The box stops asking when the datapad turns into the page, as a
        // conversation that starts does, and the change goes back. The page
        // then says so, as after Undo.
        let mut reverted = ui.vm.graphics_reverted && ui.stack.has(GRAPHICS);
        if guard.asking.is_some() {
            if let Some(change) = guard.change.take() {
                intents.0.extend(undone(change.before, &ui.vm.settings));
                reverted = true;
            }
            intents.0.push(forget_undo());
        }
        *guard = Guard::default();
        measuring.set_if_neq(Measuring::default());
        if ui.vm.graphics_reverted != reverted {
            ui.vm.graphics_reverted = reverted;
        }
        if ui.vm.keep_graphics.is_some() {
            ui.vm.keep_graphics = None;
        }
        if ui.stack.has(KEEP_SETTINGS) {
            let ui = &mut *ui;
            ui.stack.sync(KEEP_SETTINGS, false, &ui.vm);
        }
        return;
    }
    if !just_asked && let Some(left) = guard.asking.as_mut() {
        *left -= dt;
        let closed = !ui.stack.has(KEEP_SETTINGS) && answer.is_none();
        let undo = answer == Some(false) || closed || *left <= 0.0 && answer.is_none();
        if answer == Some(true) || undo {
            if undo && let Some(change) = guard.change.take() {
                intents.0.extend(undone(change.before, &ui.vm.settings));
                ui.vm.graphics_reverted = true;
            }
            intents.0.push(forget_undo());
            guard.asking = None;
            guard.change = None;
            guard.display = false;
            // Undo puts back the settings the frames before the change were
            // timed with, so those times still hold.
            if !undo {
                guard.usual.clear();
            }
        }
    } else if changed {
        ui.vm.graphics_reverted = false;
        let change = guard.change.get_or_insert_with(|| Change {
            before: graphics_values(&ui.vm.settings),
            since: 0.0,
            times: Vec::new(),
        });
        change.since = 0.0;
        change.times.clear();
    }
    if paced && guard.asking.is_none() {
        guard.usual.clear();
    }
    let timed = guard.drew_last.then_some(dt).filter(|_| docked);
    guard.drew_last = docked && cameras.iter().any(|camera| camera.is_active);
    if guard.asking.is_none()
        && let Some(time) = timed
    {
        match guard.change.as_mut() {
            Some(change) => {
                change.since = if fsr_starting { 0.0 } else { change.since + dt };
                if change.since >= SETTLE {
                    change.times.push(time);
                }
            }
            None if !enough(&guard.usual) && !fsr_starting => {
                guard.usual.push(time);
            }
            None => {}
        }
    } else if let Some(change) = guard.change.as_mut() {
        change.since = if fsr_starting { 0.0 } else { change.since + dt };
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
        // The times before stay those of when the menu opened, or of the
        // last answer, so that several changes that each slow the world a
        // little still ask once they slow it twice over.
        if slow {
            guard.asking = Some(ASK_FOR);
            ui.vm.keep_display = false;
            if let Some(note) = undo_note(&change.before, &ui.vm.settings) {
                intents
                    .0
                    .push(Intent::Setting(crate::settings::UNDO_ON_START.into(), note));
            }
        } else {
            guard.change = None;
        }
    }
    let settled = guard.change.as_ref().map(|change| change.since >= SETTLE);
    measuring.set_if_neq(Measuring {
        timing: docked && guard.asking.is_none() && settled.unwrap_or(!enough(&guard.usual)),
        settling: docked && guard.asking.is_none() && settled == Some(false),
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

/// Undo puts back every graphics setting as it was before the change: after
/// a preset, and after a change made while the settings held other values
/// than their preset bundles. Defaults on a tab names Custom as the preset
/// once the settings no longer hold its bundle.
#[cfg(feature = "probes")]
pub(crate) fn undo_probe() -> Result<String, String> {
    use crate::settings::{RESTORE, Settings};
    let graphics = |settings: &Settings| -> BTreeMap<String, String> {
        let shown = settings.values_shown();
        keys()
            .filter_map(|key| Some((key.to_string(), shown.get(key)?.clone())))
            .collect()
    };
    let undo = |settings: &mut Settings, before: &BTreeMap<String, String>| {
        if let Some(Intent::Setting(key, value)) = undone(before.clone(), &settings.values_shown())
        {
            settings.apply(&key, &value);
        }
        let wrong = not_put_back(before, &graphics(settings));
        if wrong.is_empty() { Ok(()) } else { Err(wrong) }
    };

    let mut settings = Settings::defaults();
    settings.apply("display.preset", "custom");
    settings.apply("display.bloom", "0.50");
    let before = graphics(&settings);
    settings.apply("display.preset", "ultra");
    if graphics(&settings) == before {
        return Err("the Ultra preset changed none of the graphics settings".into());
    }
    undo(&mut settings, &before)
        .map_err(|wrong| format!("Undo after the Ultra preset left {wrong:?}"))?;

    settings.apply("display.preset", "high");
    settings.apply("reset", "options_graphics_lighting");
    if settings.value("display.preset") != Some("custom") {
        return Err(format!(
            "Defaults on Lighting and Effects after High left the preset {:?} with reflections {:?}",
            settings.value("display.preset"),
            settings.value("display.ssr")
        ));
    }

    settings.apply("display.preset", "high");
    let stale = BTreeMap::from([("display.ssr".to_string(), "off".to_string())]);
    settings.apply(
        RESTORE,
        &serde_json::to_string(&stale).expect("strings serialize"),
    );
    let before = graphics(&settings);
    settings.apply("display.shadows", "low");
    undo(&mut settings, &before).map_err(|wrong| {
        format!("Undo of Shadows under a High preset that no longer holds left {wrong:?}")
    })?;
    Ok(format!(
        "Undo puts back all {} graphics settings after Ultra and after Shadows under a stale High, and Defaults after High names Custom",
        before.len()
    ))
}

/// The game stopping while the box asks puts the settings back as Undo
/// does, in the settings file too. A game killed while the box asked puts
/// them back at its next start, from the note the box left in the file.
#[cfg(feature = "probes")]
pub(crate) fn undo_at_exit_probe() -> Result<String, String> {
    use crate::settings::{Settings, UNDO_ON_START};
    let folder = std::env::temp_dir().join(format!("kjk-keep-exit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let result = (|| {
        let mut settings = Settings::load_from(Some(path.clone()));
        settings.apply("display.shadows", "low");
        let before: BTreeMap<String, String> = keys()
            .filter_map(|key| Some((key.to_string(), settings.value(key)?.to_string())))
            .collect();
        settings.apply("display.shadows", "high");
        let note = undo_note(&before, &settings.values_shown()).ok_or("no change")?;
        settings.apply(UNDO_ON_START, &note);

        let mut app = App::new();
        app.add_message::<AppExit>()
            .insert_resource(settings)
            .insert_resource(Guard {
                asking: Some(ASK_FOR / 2.0),
                change: Some(Change {
                    before,
                    since: 0.0,
                    times: Vec::new(),
                }),
                ..Guard::default()
            })
            .add_systems(Last, undo_at_exit);
        app.world_mut().write_message(AppExit::Success);
        app.update();
        let saved: BTreeMap<String, String> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or("the settings file does not read")?;
        let closed = (
            saved.get("display.shadows").cloned(),
            saved.contains_key(UNDO_ON_START),
        );
        if closed != (Some("low".into()), false) {
            return Err(format!(
                "after the game closed while the box asked, the file holds shadows {:?} and a note {}",
                closed.0, closed.1
            ));
        }

        let mut killed = Settings::load_from(Some(path.clone()));
        killed.apply("display.shadows", "high");
        killed.apply(UNDO_ON_START, &note);
        drop(killed);
        let started = Settings::load_from(Some(path.clone()));
        let after_start = (
            started.value("display.shadows").map(str::to_string),
            started.value(UNDO_ON_START).is_some(),
        );
        if after_start != (Some("low".into()), false) {
            return Err(format!(
                "after a start that found the box's note, shadows are {:?} and the note is kept: {}",
                after_start.0, after_start.1
            ));
        }

        let mut changed_since = Settings::load_from(Some(path.clone()));
        changed_since.apply("display.shadows", "high");
        changed_since.apply(UNDO_ON_START, &note);
        changed_since.apply("display.shadows", "medium");
        drop(changed_since);
        let started = Settings::load_from(Some(path.clone()));
        if started.value("display.shadows") != Some("medium") {
            return Err(format!(
                "a note whose setting changed since, as an older build would leave it, put shadows back to {:?}",
                started.value("display.shadows")
            ));
        }
        Ok("the game closed or killed while the box asks keeps Low shadows, not the High asked about, and a note older than a later change is dropped".into())
    })();
    let _ = std::fs::remove_dir_all(&folder);
    result
}

/// The box's flow, run through the guard as the game runs it, on the page,
/// where no world is timed: a box asking when the datapad turns into the
/// page closes and puts the change back; Apply on a new resolution asks on
/// the page too, and its countdown puts the window back; Keep on the
/// countdown's last frame keeps the change; Undo keeps the frame times
/// from before the change; Undo after Apply puts back the size the window
/// had, and a change being judged with it; and Frame Limit and V-Sync are
/// not judged.
#[cfg(feature = "probes")]
pub(crate) fn flow_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::settings::{RESTORE, UNDO_ON_START};
    use crate::ui_view::UiIntents;
    use ui::screen::Stack;

    let settings = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    // The guard on a menu of `screens`, the settings `now`, the guard in
    // `state` and the screens' `intents` this frame.
    let guarded = |now: &[(&str, &str)], screens: &[&str], state: Guard, intents: Vec<Intent>| {
        let vm = ViewModel {
            settings: settings(now),
            ..ViewModel::default()
        };
        let mut stack = Stack::new(ui::screens::open);
        for screen in screens {
            stack.open(screen, &vm);
        }
        let mut time = Time::<Real>::default();
        time.update_with_duration(std::time::Duration::ZERO);
        let mut app = App::new();
        app.insert_resource(time)
            .insert_resource(Ui::new(stack, None, vm, true))
            .insert_resource(UiIntents(intents))
            .insert_resource(state)
            .init_resource::<Measuring>()
            .add_systems(Update, guard);
        app
    };
    let step = |app: &mut App, seconds: f32, intents: Vec<Intent>| {
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_duration(std::time::Duration::from_secs_f32(seconds));
        app.world_mut().resource_mut::<UiIntents>().0 = intents;
        app.update();
    };
    let restored = |app: &App| -> Option<BTreeMap<String, String>> {
        app.world()
            .resource::<UiIntents>()
            .0
            .iter()
            .find_map(|intent| match intent {
                Intent::Setting(key, value) if key == RESTORE => serde_json::from_str(value).ok(),
                _ => None,
            })
    };
    let boxed = |app: &App| {
        let ui = app.world().resource::<Ui>();
        (ui.stack.has(KEEP_SETTINGS), ui.vm.keep_graphics.is_some())
    };
    let asking = |left: f32, before: &[(&str, &str)]| Guard {
        asking: Some(left),
        change: Some(Change {
            before: settings(before),
            since: 0.0,
            times: Vec::new(),
        }),
        ..Guard::default()
    };
    let size = |to: &str| Intent::Setting("display.size".into(), to.into());

    let fell_back = (|| {
        let mut app = guarded(
            &[("display.shadows", "high")],
            &[GRAPHICS, KEEP_SETTINGS],
            asking(10.0, &[("display.shadows", "low")]),
            Vec::new(),
        );
        app.update();
        let back = restored(&app);
        let ui = app.world().resource::<Ui>();
        let reverted = ui.vm.graphics_reverted;
        if boxed(&app) != (false, false)
            || back.as_ref().and_then(|back| back.get("display.shadows")) != Some(&"low".into())
            || !reverted
        {
            return Err(format!(
                "the box and its countdown {:?}, put back {back:?}, the page told {reverted}",
                boxed(&app)
            ));
        }
        Ok("the box closes and Low shadows come back".to_string())
    })();

    let new_window = (|| {
        let now = [("display.size", "1280x720"), ("display.mode", "window")];
        let mut app = guarded(&now, &[GRAPHICS], Guard::default(), vec![size("1920x1080")]);
        app.update();
        let noted = app
            .world()
            .resource::<UiIntents>()
            .0
            .iter()
            .any(|intent| matches!(intent, Intent::Setting(key, _) if key == UNDO_ON_START));
        let display = app.world().resource::<Ui>().vm.keep_display;
        if boxed(&app) != (true, true) || !noted || !display {
            return Err(format!(
                "after Apply the box and its countdown {:?}, the note {noted}, about the display {display}",
                boxed(&app)
            ));
        }
        // The game applies the new size after the guard, as Apply asked.
        app.world_mut()
            .resource_mut::<Ui>()
            .vm
            .settings
            .insert("display.size".into(), "1920x1080".into());
        step(&mut app, ASK_FOR + 1.0, Vec::new());
        let back = restored(&app);
        if boxed(&app) != (false, false)
            || back.as_ref().and_then(|back| back.get("display.size")) != Some(&"1280x720".into())
        {
            return Err(format!(
                "after the countdown the box and its countdown {:?}, put back {back:?}",
                boxed(&app)
            ));
        }
        let mut kept = guarded(&now, &[GRAPHICS], Guard::default(), vec![size("1920x1080")]);
        kept.update();
        step(&mut kept, 1.0, vec![Intent::KeepGraphics(true)]);
        if boxed(&kept) != (false, false) || restored(&kept).is_some() {
            return Err("Keep after a new resolution put the window back".into());
        }
        Ok(
            "the page asks after Apply; the countdown puts 1280x720 back, and Keep keeps 1920x1080"
                .to_string(),
        )
    })();

    let last_frame = (|| {
        let display = Guard {
            display: true,
            usual: vec![0.02; LEAST_FRAMES],
            ..asking(0.5, &[("display.size", "1280x720")])
        };
        let mut kept = guarded(
            &[("display.size", "1920x1080")],
            &[GRAPHICS, KEEP_SETTINGS],
            display,
            Vec::new(),
        );
        step(&mut kept, 0.0, Vec::new());
        step(&mut kept, 1.0, vec![Intent::KeepGraphics(true)]);
        if restored(&kept).is_some() {
            return Err("Keep on the countdown's last frame put the change back".into());
        }
        let undone = Guard {
            display: true,
            usual: vec![0.02; LEAST_FRAMES],
            ..asking(5.0, &[("display.size", "1280x720")])
        };
        let mut undo = guarded(
            &[("display.size", "1920x1080")],
            &[GRAPHICS, KEEP_SETTINGS],
            undone,
            Vec::new(),
        );
        step(&mut undo, 0.0, Vec::new());
        step(&mut undo, 0.1, vec![Intent::KeepGraphics(false)]);
        let usual = undo.world().resource::<Guard>().usual.len();
        if restored(&undo).is_none() || usual != LEAST_FRAMES {
            return Err(format!(
                "Undo put back {:?} and kept {usual} frame times",
                restored(&undo)
            ));
        }
        Ok("Keep wins on the last frame, and Undo keeps the 5 frame times from before".to_string())
    })();

    let window_shown = (|| {
        let shown = |app: &mut App, mode: &str, size: &str| {
            app.world_mut().resource_mut::<Ui>().vm.displays = vec![ui::vm::DisplayChoice {
                mode: mode.into(),
                size: size.into(),
                label: String::new(),
                current: true,
            }];
        };
        let note = |app: &App| -> Option<BTreeMap<String, (String, String)>> {
            app.world()
                .resource::<UiIntents>()
                .0
                .iter()
                .find_map(|intent| match intent {
                    Intent::Setting(key, value) if key == UNDO_ON_START => {
                        serde_json::from_str(value).ok()
                    }
                    _ => None,
                })
        };
        let default = [("display.size", ""), ("display.mode", "window")];
        let mut app = guarded(
            &default,
            &[GRAPHICS],
            Guard::default(),
            vec![size("1920x1080")],
        );
        shown(&mut app, "window", "1280x720");
        app.update();
        app.world_mut()
            .resource_mut::<Ui>()
            .vm
            .settings
            .insert("display.size".into(), "1920x1080".into());
        step(&mut app, ASK_FOR + 1.0, Vec::new());
        let back = restored(&app);
        if back.as_ref().and_then(|back| back.get("display.size")) != Some(&"1280x720".into()) {
            return Err(format!(
                "from a default size the countdown put back {back:?}"
            ));
        }
        let by_hand = [("display.size", "1280x720"), ("display.mode", "window")];
        let mut same = guarded(
            &by_hand,
            &[GRAPHICS],
            Guard::default(),
            vec![size("1280x720")],
        );
        shown(&mut same, "window", "1600x900");
        same.update();
        if boxed(&same) != (true, true) {
            return Err("Apply of 1280x720 on a window made 1600x900 by hand did not ask".into());
        }
        let mut pending = guarded(
            &[
                ("display.shadows", "ultra"),
                ("display.size", "1280x720"),
                ("display.mode", "window"),
            ],
            &[GRAPHICS],
            Guard {
                asking: None,
                ..asking(0.0, &[("display.shadows", "low")])
            },
            vec![size("1920x1080")],
        );
        shown(&mut pending, "window", "1280x720");
        pending.update();
        let noted = note(&pending);
        let shadows = noted.as_ref().and_then(|note| note.get("display.shadows"));
        if shadows != Some(&("low".into(), "ultra".into())) {
            return Err(format!("Apply during a judged change noted {noted:?}"));
        }
        Ok(
            "Undo puts back the window's own size, a window sized by hand asks, and a \
            change being judged is noted with the window"
                .to_string(),
        )
    })();

    let pacing = {
        let judged = |key: &str, value: &str| is_graphics_change(key, value);
        let faults: Vec<&str> = [
            ("display.frame_limit", "30", false),
            ("display.vsync", "true", false),
            ("display.gamma", "0.60", false),
            ("display.shadows", "low", true),
            ("reset", "options_graphics_quality", true),
        ]
        .iter()
        .filter(|(key, value, wanted)| judged(key, value) != *wanted)
        .map(|(key, ..)| *key)
        .collect();
        if faults.is_empty() {
            Ok(
                "Frame Limit, V-Sync and Gamma are not judged, Shadows and Defaults are"
                    .to_string(),
            )
        } else {
            Err(format!("judged wrongly: {faults:?}"))
        }
    };

    vec![
        ("keep box when the datapad turns into the page", fell_back),
        ("keep box after a new resolution", new_window),
        ("keep box answered on its last frame", last_frame),
        (
            "keep box after Apply puts back the window as it was",
            window_shown,
        ),
        ("frame pacing changes not judged", pacing),
    ]
}
