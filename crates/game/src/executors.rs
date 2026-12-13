//! Which schedules run their systems on one thread. Bevy's multithreaded
//! executor hands each system to the task pool and waits for it; a schedule
//! of many short systems (the render graph's nodes, run once per camera)
//! spends more on those hand-overs than the systems take.
//!
//! On macOS a window's surface is made by a render system that must run on
//! the main thread, and only the multithreaded executor sends it there: run
//! on one thread, it ran on the render thread and every windowed run
//! panicked at startup (2026-11-08, an M4 Pro Mac: the default and
//! `render` alone crashed, `main,graph` and `none` opened). So on macOS a
//! run with a window keeps the render schedule multithreaded whatever
//! `KJK_EXEC` names; headless runs make no surface and still take it.

use bevy::app::{FixedMainScheduleOrder, MainScheduleOrder};
use bevy::core_pipeline::{Core2d, Core3d};
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel, SingleThreadedExecutor};
use bevy::prelude::*;
use bevy::render::renderer::RenderGraph;
use bevy::render::{ExtractSchedule, Render, RenderApp};
use bevy::winit::WinitPlugin;

/// The schedules run on one thread: the main app's, the render
/// schedule and the render graph's (measured 2026-11-07, 1920x1080 on a
/// Ryzen 7 3700X: Harbinger 130 to 141 fps, the Dune Sea 219 to 230; the
/// extract schedule on one thread was slower). `allmain` is `main` and the
/// main app's other per-frame schedules (2026-12-13, perf server: Nar
/// Shaddaa's Refugee Landing Pad and the Taris cantina 0.04 to 0.48 ms a
/// frame faster on an i7-8700K with Vulkan, the landing pad on an M4 Max
/// the same to 0.13 ms faster).
const DEFAULT: &str = "allmain,render,graph";

/// Whether the window's surface must be made on the main thread, as Bevy
/// has it for these.
const SURFACE_ON_MAIN_THREAD: bool = cfg!(any(target_os = "macos", target_os = "ios"));

pub struct ExecutorsPlugin;

impl Plugin for ExecutorsPlugin {
    fn build(&self, _app: &mut App) {}

    fn finish(&self, app: &mut App) {
        // `KJK_EXEC` names others (a comma list; `none` for none), to
        // measure against.
        let modes = std::env::var("KJK_EXEC").unwrap_or_else(|_| DEFAULT.to_string());
        let has = |mode: &str| modes.split(',').any(|named| named == mode);
        fn single(app: &mut SubApp, label: impl ScheduleLabel) {
            app.edit_schedule(label, |schedule| {
                schedule.set_executor(SingleThreadedExecutor::new());
            });
        }
        let windowed = app.is_plugin_added::<WinitPlugin>();
        if has("main") {
            let main = app.main_mut();
            single(main, First);
            single(main, PreUpdate);
            single(main, Update);
            single(main, PostUpdate);
            single(main, Last);
        }
        // `allmain`: every schedule of the main app's frame. These are
        // `main`'s five and the others that Bevy runs on the multithreaded
        // executor: the fixed-step ones, `StateTransition`, `SpawnScene` and
        // the like. The startup schedules stay multithreaded, because they
        // run once, during loading.
        if has("allmain") {
            let main = app.main_mut();
            let mut labels: Vec<InternedScheduleLabel> = Vec::new();
            if let Some(order) = main.world().get_resource::<MainScheduleOrder>() {
                labels.extend(order.labels.iter().copied());
            }
            if let Some(order) = main.world().get_resource::<FixedMainScheduleOrder>() {
                labels.extend(order.labels.iter().copied());
            }
            for label in labels {
                single(main, label);
            }
        }
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        if has("graph") {
            single(render, Core3d);
            single(render, Core2d);
            single(render, RenderGraph);
        }
        let mut note = "";
        if has("render") {
            if SURFACE_ON_MAIN_THREAD && windowed {
                note = " (render stays multithreaded: macOS makes the window's surface on the main thread)";
            } else {
                single(render, Render);
            }
        }
        if has("extract") {
            single(render, ExtractSchedule);
        }
        info!("single-threaded schedules: {modes}{note}");
        shuffle(render);
    }
}

/// `KJK_SHUFFLE_SEED` is a debugging switch. When it is set to a number,
/// Bevy puts the render schedules' systems that have no stated order into
/// an order drawn from that seed. A picture that changes with the seed shows
/// two render systems that rely on an order nobody stated.
/// `KJK_SHUFFLE_SCHEDULES` names the schedules to shuffle (a comma list of
/// `render`, `graph`, `core3d` and `core2d`), all four when it is not set.
fn shuffle(render: &mut SubApp) {
    let Some(seed) = std::env::var("KJK_SHUFFLE_SEED")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
    else {
        return;
    };
    let named = std::env::var("KJK_SHUFFLE_SCHEDULES").ok();
    let wanted = |name: &str| {
        named
            .as_deref()
            .is_none_or(|named| named.split(',').any(|named| named == name))
    };
    for (name, label) in [
        ("render", Render.intern()),
        ("graph", RenderGraph.intern()),
        ("core3d", Core3d.intern()),
        ("core2d", Core2d.intern()),
    ] {
        if !wanted(name) {
            continue;
        }
        render.edit_schedule(label, |schedule| {
            let mut settings = schedule.get_build_settings();
            settings.shuffle_seed = Some(seed);
            schedule.set_build_settings(settings);
        });
    }
    info!("render schedules shuffled with seed {seed}");
}
