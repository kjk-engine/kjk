//! The perf server: one long-lived run that measures many variants of the
//! same scene (`KJK_PERF_SERVE=<folder>`).
//!
//! The run loads its area once. It then takes jobs from `<folder>/jobs`,
//! one `.json` file each, and writes each job's result to
//! `<folder>/results/<job>.json`. A job names camera views and variants.
//! A variant is a folder of shaders, a set of runtime settings, or both.
//! For every view the variants take turns in short blocks of frames, in
//! the order A B B A A B and so on, so a slow drift of the machine's speed
//! falls on both alike. After each switch the run waits until no pipeline is
//! compiling and then lets some frames pass before it records any.
//!
//! For each recorded frame the run keeps the wall time between frames, the
//! main schedules' CPU time, the render schedule's CPU time, and the GPU
//! time of every render and compute pass. The GPU times come from one
//! timestamp pair per pass, which the vendored wgpu-core gives every pass
//! that asks for none of its own (`wgpu_core::auto_times`). A pass's
//! "exclusive" time is the part of its start-to-end time that no pass
//! started earlier already covers. The exclusive times of a frame's passes
//! add up to the time the GPU was busy with the frame.
//!
//! While no job runs, the run draws about two frames a second, so it leaves
//! the GPU to others. `<folder>/status.json` says what it is doing.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CachedPipelineState, CommandEncoderDescriptor, MapMode,
    PipelineCache, WgpuFeatures,
};
use bevy::render::renderer::{
    PendingCommandBuffers, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue,
};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::Shader;
use perf_job::{Block, BlockResult, Clock, Job, JobResult, PassSums, Variant, plan};
use serde_json::json;
use ui::intent::Intent;

use crate::visual_settings::VisualSettings;

/// The folder the server serves, when `KJK_PERF_SERVE` names one.
pub(crate) fn folder() -> Option<PathBuf> {
    std::env::var_os("KJK_PERF_SERVE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// How long the server may stay idle before it ends by itself, from
/// `KJK_PERF_IDLE_EXIT` in seconds. `perf-job` gives it to the servers that
/// only one job uses, so they end even when that job's client is killed.
fn idle_limit() -> Option<Duration> {
    std::env::var("KJK_PERF_IDLE_EXIT")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .map(Duration::from_secs)
}

/// Queries in the timer's query set (wgpu's most for one set).
const QUERIES: u32 = 4096;
/// The most passes one frame can time (`KJK_PERF_PASSES` overrides it).
/// Nar Shaddaa's Refugee Landing Pad (301nar) draws about 50. The rest of
/// the query set gives frames in flight a slot each (4096 / 2 / 96 = 21
/// slots).
const PASSES: u32 = 96;
/// Wall frames a second while idle.
const IDLE_SLEEP: Duration = Duration::from_millis(500);
/// Frames in a row with no pipeline compiling before a variant counts as ready.
const READY_FRAMES: u32 = 5;
/// The fewest frames after a switch before pipelines are checked.
const SWITCH_FRAMES: u32 = 10;
/// How long a switch may wait for its pipelines.
const PIPELINE_LIMIT: Duration = Duration::from_secs(300);
/// The fewest frames after start-up before the first job.
const WARM_FRAMES: u32 = 240;

pub(crate) struct PerfServerPlugin;

impl Plugin for PerfServerPlugin {
    fn build(&self, app: &mut App) {
        let Some(folder) = folder() else {
            return;
        };
        for sub in ["jobs", "results"] {
            if let Err(error) = std::fs::create_dir_all(folder.join(sub)) {
                error!("perf server: {}: {error}", folder.join(sub).display());
            }
        }
        info!("perf server: serving {}", folder.display());
        let shared = Shared::default();
        app.insert_resource(shared.clone())
            .insert_resource(Server::new(folder))
            .init_resource::<Tag>()
            .init_resource::<MainSamples>()
            .add_plugins(ExtractResourcePlugin::<Tag>::default())
            .add_systems(console::FrameStart, frame_started)
            .add_systems(console::FrameEnd, frame_ended)
            .add_systems(
                Update,
                serve
                    .after(console::ConsoleQueue)
                    .before(crate::settings::Applied),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .insert_resource(shared)
            .add_systems(
                Render,
                (
                    limit_in_flight
                        .in_set(RenderSystems::ExtractCommands)
                        .before(render_started),
                    render_started.in_set(RenderSystems::ExtractCommands),
                    open_frame.in_set(RenderSystems::ExtractCommands),
                    (mark_submitted, read_back, count_pipelines).in_set(RenderSystems::Cleanup),
                    render_ended.in_set(RenderSystems::PostCleanup),
                ),
            )
            .add_systems(
                RenderGraph,
                close_frame
                    .after(RenderGraphSystems::Render)
                    .before(RenderGraphSystems::Submit),
            );
    }

    fn finish(&self, app: &mut App) {
        if folder().is_none() {
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let device = render_app.world().resource::<RenderDevice>().clone();
        let shared = render_app.world().resource::<Shared>().clone();
        if let Some(frames) = std::env::var("KJK_PERF_DUMP")
            .ok()
            .and_then(|n| n.parse().ok())
        {
            shared.0.dump.store(frames, Ordering::Release);
        }
        if let Some(info) = render_app
            .world()
            .get_resource::<bevy::render::renderer::RenderAdapterInfo>()
            && let Ok(mut adapter) = shared.0.adapter.lock()
        {
            *adapter = format!("{:?} {}", info.backend, info.name);
        }
        // A pass's own start and end timestamps need only TIMESTAMP_QUERY,
        // on every backend; timestamps inside a pass are never used.
        if !device.features().contains(WgpuFeatures::TIMESTAMP_QUERY) {
            let why = "the device does not offer TIMESTAMP_QUERY";
            warn!("perf server: {why}, so passes are not timed");
            if let Ok(mut timer) = shared.0.timer.lock() {
                *timer = why.into();
            }
            return;
        }
        if let Ok(mut timer) = shared.0.timer.lock() {
            *timer = "on".into();
        }
        let period_ns = f64::from(
            render_app
                .world()
                .resource::<RenderQueue>()
                .get_timestamp_period(),
        );
        let set = device
            .wgpu_device()
            .create_query_set(&wgpu::QuerySetDescriptor {
                label: Some(wgpu_core::auto_times::LABEL),
                ty: wgpu::QueryType::Timestamp,
                count: QUERIES,
            });
        let passes = std::env::var("KJK_PERF_PASSES")
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|&value| value > 0 && value * 2 <= QUERIES)
            .unwrap_or(PASSES);
        let per_slot = passes * 2;
        let bytes = u64::from(per_slot) * 8;
        let slots = (0..QUERIES / per_slot)
            .map(|index| Slot {
                first: index * per_slot,
                resolved: device.create_buffer(&BufferDescriptor {
                    label: Some("perf_server_resolved"),
                    size: bytes,
                    usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                read: device.create_buffer(&BufferDescriptor {
                    label: Some("perf_server_read"),
                    size: bytes,
                    usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(FREE)),
                passes: Vec::new(),
                tag: 0,
                last: Arc::new(Mutex::new(Vec::new())),
            })
            .collect::<Vec<_>>();
        info!(
            "perf server: timing up to {passes} passes a frame in {} slots (timestamp period {period_ns:.3} ns)",
            slots.len()
        );
        render_app.insert_resource(Timer {
            device,
            set,
            period_ns,
            per_slot,
            slots,
            current: None,
        });
    }
}

// ---------------------------------------------------------------------------
// What the two worlds share.

/// Readings the render world hands to the main world.
#[derive(Resource, Clone, Default)]
struct Shared(Arc<SharedInner>);

#[derive(Default)]
struct SharedInner {
    /// Pipelines waiting to compile, and those that failed, last frame.
    waiting: AtomicUsize,
    failed: AtomicUsize,
    /// GPU readings by tag.
    gpu: Mutex<HashMap<u64, Vec<GpuFrame>>>,
    /// Frames that were not timed, by tag and why.
    untimed: Mutex<HashMap<u64, BTreeMap<String, u32>>>,
    /// Frames whose raw timestamps are still to be written to the log
    /// (`KJK_PERF_DUMP`).
    dump: AtomicUsize,
    /// The last timestamp of the latest frame read back.
    frame_end: AtomicU64,
    /// Frames the render thread submitted, and those the GPU finished.
    submitted: AtomicU64,
    finished: AtomicU64,
    /// The render schedule's wall ms, and the render thread's CPU ms, by tag.
    render: Mutex<HashMap<u64, Vec<f32>>>,
    render_cpu: Mutex<HashMap<u64, Vec<f32>>>,
    /// Frames whose passes could not all be timed.
    missed: AtomicUsize,
    /// The timer's state ("on", or why not), and the backend and adapter.
    timer: Mutex<String>,
    adapter: Mutex<String>,
}

/// The block a frame belongs to (0: none), whether its passes are timed,
/// and whether it waits for the frames before it to finish on the GPU.
#[derive(Resource, Clone, Copy, Default, ExtractResource)]
#[extract_app(bevy::render::RenderApp)]
struct Tag {
    id: u64,
    timer: bool,
    serial: bool,
}

/// One frame's GPU time: the time the GPU was busy with its passes, from
/// its first pass's start to its last pass's end, and each pass's
/// exclusive and own time (ms) by label, with how many passes had it.
struct GpuFrame {
    busy: f64,
    span: f64,
    passes: Vec<(String, f64, f64, u32)>,
    /// Passes whose timestamps were not written this frame, by label.
    dropped: Vec<String>,
    /// The frame's last timestamp, where the next frame's time may start.
    end: u64,
}

// ---------------------------------------------------------------------------
// The render world's timer.

const FREE: u8 = 0;
const RECORDED: u8 = 1;
const READING: u8 = 2;

#[derive(Resource)]
struct Timer {
    device: RenderDevice,
    set: wgpu::QuerySet,
    period_ns: f64,
    per_slot: u32,
    slots: Vec<Slot>,
    current: Option<usize>,
}

struct Slot {
    first: u32,
    resolved: Buffer,
    read: Buffer,
    state: Arc<AtomicU8>,
    passes: Vec<(String, u32)>,
    tag: u64,
    /// The timestamps this slot read last time: a timestamp that did not
    /// change was not written again.
    last: Arc<Mutex<Vec<u64>>>,
}

/// How many frames may be on the GPU at once: 3, as a swapchain allows, or
/// 1 for frames whose passes are timed, so that no pass's interval holds
/// another frame's work. Headless, nothing else keeps the CPU from running
/// far ahead of the GPU, which makes frame times come in bursts.
fn limit_in_flight(device: Res<RenderDevice>, tag: Option<Res<Tag>>, shared: Res<Shared>) {
    let most = if tag.is_some_and(|tag| tag.serial) {
        1
    } else {
        3
    };
    let waited = Instant::now();
    while shared.0.submitted.load(Ordering::Acquire)
        >= shared.0.finished.load(Ordering::Acquire) + most
        && waited.elapsed() < Duration::from_secs(2)
    {
        let _ = device.poll(wgpu::PollType::Poll);
        std::thread::sleep(Duration::from_micros(100));
    }
}

/// Counts this frame as submitted, and as finished once the GPU is done
/// with it.
fn mark_submitted(queue: Res<RenderQueue>, shared: Res<Shared>) {
    let frame = shared.0.submitted.fetch_add(1, Ordering::AcqRel) + 1;
    let shared = shared.clone();
    queue.on_submitted_work_done(move || {
        shared.0.finished.fetch_max(frame, Ordering::AcqRel);
    });
}

/// Counts a frame of block `tag` that was not timed, and why.
fn untimed(shared: &Shared, tag: u64, why: &str) {
    if let Ok(mut untimed) = shared.0.untimed.lock() {
        *untimed
            .entry(tag)
            .or_default()
            .entry(why.into())
            .or_default() += 1;
    }
}

fn open_frame(timer: Option<ResMut<Timer>>, tag: Option<Res<Tag>>, shared: Res<Shared>) {
    let (Some(mut timer), Some(tag)) = (timer, tag) else {
        return;
    };
    timer.current = None;
    if tag.id == 0 || !tag.timer {
        return;
    }
    // Headless, no swapchain keeps the CPU from running many frames ahead
    // of the GPU, so the slots can all be waiting for their frames. Then
    // the render thread waits for the oldest to be read back, as it would
    // wait for a swapchain image, so that every frame is timed.
    let free = |timer: &Timer| {
        timer
            .slots
            .iter()
            .position(|slot| slot.state.load(Ordering::Acquire) == FREE)
    };
    let waited = Instant::now();
    let mut found = free(&timer);
    while found.is_none() && waited.elapsed() < Duration::from_secs(2) {
        let _ = timer.device.poll(wgpu::PollType::Poll);
        std::thread::sleep(Duration::from_micros(100));
        found = free(&timer);
    }
    let Some(index) = found else {
        untimed(&shared, tag.id, "no free query slot");
        return;
    };
    let per_slot = timer.per_slot;
    let slot = &mut timer.slots[index];
    slot.tag = tag.id;
    slot.passes.clear();
    wgpu_core::auto_times::open(slot.first, per_slot);
    timer.current = Some(index);
}

fn close_frame(
    timer: Option<ResMut<Timer>>,
    mut pending: ResMut<PendingCommandBuffers>,
    shared: Res<Shared>,
) {
    let Some(mut timer) = timer else {
        return;
    };
    let Some(index) = timer.current.take() else {
        return;
    };
    let (passes, missed) = wgpu_core::auto_times::close();
    if missed > 0 {
        shared.0.missed.fetch_add(1, Ordering::Relaxed);
    }
    if passes.is_empty() {
        let tag = timer.slots[index].tag;
        untimed(&shared, tag, "no pass took timestamps");
        return;
    }
    let used = passes.len() as u32 * 2;
    let device = timer.device.clone();
    let set = timer.set.clone();
    let slot = &mut timer.slots[index];
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("perf_server"),
    });
    encoder.resolve_query_set(&set, slot.first..slot.first + used, &slot.resolved, 0);
    encoder.copy_buffer_to_buffer(&slot.resolved, 0, &slot.read, 0, u64::from(used) * 8);
    pending.push([encoder.finish()]);
    slot.passes = passes;
    slot.state.store(RECORDED, Ordering::Release);
}

fn read_back(timer: Option<Res<Timer>>, shared: Res<Shared>) {
    let Some(timer) = timer else {
        return;
    };
    for slot in &timer.slots {
        if slot
            .state
            .compare_exchange(RECORDED, READING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            continue;
        }
        let read = slot.read.clone();
        let state = slot.state.clone();
        let last = slot.last.clone();
        let shared = shared.clone();
        let first = slot.first;
        let passes: Vec<(String, u32)> = slot
            .passes
            .iter()
            .map(|(label, at)| (label.clone(), at - first))
            .collect();
        let tag = slot.tag;
        let period_ns = timer.period_ns;
        let used = passes.len() * 2;
        slot.read.slice(..).map_async(MapMode::Read, move |result| {
            if result.is_ok() {
                let stamps: Option<Vec<u64>> = read.slice(..).get_mapped_range().ok().map(|data| {
                    (0..used)
                        .map(|at| {
                            u64::from_le_bytes(
                                data[at * 8..at * 8 + 8].try_into().expect("8 bytes"),
                            )
                        })
                        .collect()
                });
                read.unmap();
                if let (Some(stamps), Ok(mut last)) = (stamps, last.lock()) {
                    if shared
                        .0
                        .dump
                        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                            left.checked_sub(1)
                        })
                        .is_ok()
                    {
                        dump(&passes, &stamps, &last, period_ns);
                    }
                    let after = shared.0.frame_end.load(Ordering::Acquire);
                    let frame = attribute(&passes, &stamps, &last, period_ns, after);
                    if let Some(frame) = &frame {
                        shared.0.frame_end.store(frame.end, Ordering::Release);
                    }
                    *last = stamps;
                    match frame {
                        Some(frame) => {
                            if let Ok(mut gpu) = shared.0.gpu.lock() {
                                gpu.entry(tag).or_default().push(frame);
                            }
                        }
                        None => untimed(&shared, tag, "every pass unwritten"),
                    }
                }
            }
            state.store(FREE, Ordering::Release);
        });
    }
    let _ = timer.device.poll(wgpu::PollType::Poll);
}

/// Writes one frame's raw timestamps to the log, in µs from the frame's
/// earliest, in the order the passes were encoded.
fn dump(passes: &[(String, u32)], stamps: &[u64], last: &[u64], period_ns: f64) {
    let first = stamps.iter().copied().filter(|&t| t > 0).min().unwrap_or(0);
    let us = |t: u64| (t.saturating_sub(first)) as f64 * period_ns / 1.0e3;
    let mut text = String::from("perf server: raw frame (label: start-end µs)");
    for (label, at) in passes {
        let (b, e) = (*at as usize, *at as usize + 1);
        let (begin, end) = (
            stamps.get(b).copied().unwrap_or(0),
            stamps.get(e).copied().unwrap_or(0),
        );
        let stale = last.get(b) == Some(&begin) || last.get(e) == Some(&end);
        text.push_str(&format!(
            "\n  {label}: {:.1}-{:.1}{}",
            us(begin),
            us(end),
            if stale { " (unchanged)" } else { "" }
        ));
    }
    info!("{text}");
}

/// One frame's passes and their timestamps as a `GpuFrame`. A pass whose
/// timestamps were not written this frame is dropped.
/// `after` is where the previous frame's passes ended (0: unknown). The GPU
/// finishes frames in order, so time before it belongs to the previous
/// frame, even when this frame's first passes were scheduled during it.
fn attribute(
    passes: &[(String, u32)],
    stamps: &[u64],
    last: &[u64],
    period_ns: f64,
    after: u64,
) -> Option<GpuFrame> {
    let ms = |ticks: u64| ticks as f64 * period_ns / 1.0e6;
    let mut kept: Vec<(&str, u64, u64)> = Vec::with_capacity(passes.len());
    let mut dropped = Vec::new();
    for (label, at) in passes {
        let (b, e) = (*at as usize, *at as usize + 1);
        let (Some(&begin), Some(&end)) = (stamps.get(b), stamps.get(e)) else {
            dropped.push(label.clone());
            continue;
        };
        let stale = last.get(b) == Some(&begin) || last.get(e) == Some(&end);
        if begin == 0 || end < begin || stale || ms(end - begin) > 500.0 {
            dropped.push(label.clone());
            continue;
        }
        kept.push((label, begin, end));
    }
    if kept.is_empty() {
        return None;
    }
    let frame_end = kept.iter().map(|&(_, _, end)| end).max().unwrap_or(0);
    if after > 0 && after < frame_end {
        for pass in &mut kept {
            pass.1 = pass.1.max(after).min(pass.2);
        }
    }
    // Each stretch of time between two timestamps goes to the pass that
    // ends first among the passes under way. A pass's start can come long
    // before its work, when the GPU schedules it behind others (Metal, in a
    // shared command buffer); the pass that ends first is the one working.
    // A stretch with no pass under way is idle and goes to nobody, so the
    // passes' times add up to the busy time.
    let first = kept.iter().map(|&(_, begin, _)| begin).min().unwrap_or(0);
    let last_end = kept.iter().map(|&(_, _, end)| end).max().unwrap_or(first);
    let mut points: Vec<u64> = kept
        .iter()
        .flat_map(|&(_, begin, end)| [begin, end])
        .collect();
    points.sort_unstable();
    points.dedup();
    let mut exclusive = vec![0.0; kept.len()];
    for window in points.windows(2) {
        let (from, to) = (window[0], window[1]);
        let working = kept
            .iter()
            .enumerate()
            .filter(|&(_, &(_, begin, end))| begin <= from && end >= to)
            .min_by_key(|&(at, &(_, _, end))| (end, at))
            .map(|(at, _)| at);
        if let Some(at) = working {
            exclusive[at] += ms(to - from);
        }
    }
    let mut by_label: Vec<(String, f64, f64, u32)> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut busy = 0.0;
    for (at, &(label, begin, end)) in kept.iter().enumerate() {
        busy += exclusive[at];
        let at_label = *index.entry(label).or_insert_with(|| {
            by_label.push((label.to_owned(), 0.0, 0.0, 0));
            by_label.len() - 1
        });
        let entry = &mut by_label[at_label];
        entry.1 += exclusive[at];
        entry.2 += ms(end - begin);
        entry.3 += 1;
    }
    Some(GpuFrame {
        busy,
        span: ms(last_end - first),
        passes: by_label,
        dropped,
        end: frame_end,
    })
}

fn count_pipelines(cache: Res<PipelineCache>, shared: Res<Shared>) {
    let failed = cache
        .pipelines()
        .filter(|pipeline| matches!(pipeline.state, CachedPipelineState::Err(_)))
        .count();
    shared
        .0
        .waiting
        .store(cache.waiting_pipelines().count(), Ordering::Release);
    shared.0.failed.store(failed, Ordering::Release);
}

/// When this render frame's schedule started, and its tag.
#[derive(Resource, Default)]
struct RenderClock(Option<(Instant, Option<f64>, u64)>);

/// This thread's CPU time so far, in ms (`None` where it cannot be read).
fn thread_cpu_ms() -> Option<f64> {
    #[cfg(unix)]
    {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `now` is a valid timespec for the call to fill.
        let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
        (read == 0).then(|| now.tv_sec as f64 * 1000.0 + now.tv_nsec as f64 / 1.0e6)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Exclusive, so it runs before every system of the later render sets.
fn render_started(world: &mut World) {
    let tag = world.get_resource::<Tag>().map_or(0, |tag| tag.id);
    world.insert_resource(RenderClock(Some((Instant::now(), thread_cpu_ms(), tag))));
}

/// Exclusive, so it runs after every system of the earlier render sets.
fn render_ended(world: &mut World) {
    let Some((started, cpu, tag)) = world
        .get_resource_mut::<RenderClock>()
        .and_then(|mut c| c.0.take())
    else {
        return;
    };
    if tag == 0 {
        return;
    }
    let ms = started.elapsed().as_secs_f32() * 1000.0;
    let shared = world.resource::<Shared>().0.clone();
    if let Ok(mut render) = shared.render.lock() {
        render.entry(tag).or_default().push(ms);
    }
    if let (Some(cpu), Some(now)) = (cpu, thread_cpu_ms())
        && let Ok(mut render_cpu) = shared.render_cpu.lock()
    {
        render_cpu.entry(tag).or_default().push((now - cpu) as f32);
    }
}

// ---------------------------------------------------------------------------
// The main world's frames.

/// The main world's samples by tag: wall ms between frame starts and the
/// main schedules' ms.
#[derive(Resource, Default)]
struct MainSamples {
    started: Option<Instant>,
    /// The main thread's CPU ms when this frame started.
    cpu_started: Option<f64>,
    main_cpu: HashMap<u64, Vec<f32>>,
    /// The tag of the frame that started at `started`.
    tag: u64,
    wall: HashMap<u64, Vec<f32>>,
    main: HashMap<u64, Vec<f32>>,
}

fn frame_started(mut samples: ResMut<MainSamples>) {
    let now = Instant::now();
    if let Some(started) = samples.started
        && samples.tag != 0
    {
        let id = samples.tag;
        let ms = (now - started).as_secs_f32() * 1000.0;
        samples.wall.entry(id).or_default().push(ms);
    }
    samples.started = Some(now);
    samples.cpu_started = thread_cpu_ms();
    // The tag set by this frame's `serve` is known only at its end.
    samples.tag = 0;
}

fn frame_ended(mut samples: ResMut<MainSamples>, tag: Res<Tag>) {
    samples.tag = tag.id;
    if tag.id == 0 {
        return;
    }
    if let Some(started) = samples.started {
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        samples.main.entry(tag.id).or_default().push(ms);
    }
    // The frame's first and last systems can run on different threads, and
    // then the difference means nothing.
    if let (Some(cpu), Some(now)) = (samples.cpu_started, thread_cpu_ms())
        && now >= cpu
    {
        samples
            .main_cpu
            .entry(tag.id)
            .or_default()
            .push((now - cpu) as f32);
    }
}

// ---------------------------------------------------------------------------
// Jobs.

/// Each graphics option, and the settings that override it from the
/// environment, its master switches included. A variant that changes an
/// option drops those settings, so the option takes effect even when the
/// area's start-up settings set them.
const OPTION_SETTINGS: &[(&str, &[&str])] = &[
    ("display.tonemap", &["KJK_TONEMAP"]),
    ("display.bloom", &["KJK_BLOOM"]),
    ("display.exposure_bias", &["KJK_EXPOSURE_BIAS"]),
    ("display.dark_room_light", &["KJK_DARK_ROOM_LIGHT"]),
    ("display.pbr", &["KJK_PBR"]),
    ("display.pbr_specular", &["KJK_PBR_SPECULAR"]),
    ("display.ambient_occlusion", &["KJK_AO"]),
    ("display.ao_strength", &["KJK_AO_STRENGTH"]),
    (
        "display.contact_shadows",
        &["KJK_CONTACT_SHADOWS", "KJK_PHASE5"],
    ),
    ("display.water", &["KJK_WATER", "KJK_PHASE5"]),
    ("display.ssr", &["KJK_SSR", "KJK_PHASE5"]),
    ("display.ssr_strength", &["KJK_SSR_STRENGTH"]),
    ("display.volumetrics", &["KJK_VOLUMETRICS", "KJK_PHASE5"]),
    (
        "display.volumetrics_strength",
        &["KJK_VOLUMETRICS_STRENGTH"],
    ),
    (
        "display.soft_particles",
        &["KJK_SOFT_PARTICLES", "KJK_PHASE5"],
    ),
    (
        "display.rt_direct",
        &["KJK_RT_DIRECT", "KJK_RT", "KJK_PHASE6"],
    ),
    ("display.rt_gi", &["KJK_RTGI", "KJK_RT", "KJK_PHASE6"]),
    ("display.rt_gi_strength", &["KJK_RTGI_STRENGTH"]),
    (
        "display.rt_reflections",
        &["KJK_RT_REFLECTIONS", "KJK_RT", "KJK_PHASE6"],
    ),
    ("display.overlay_key", &["KJK_OVERLAY_KEY"]),
    ("display.msaa", &["KJK_AA"]),
];

/// Refuses a job this server cannot run as asked. A variant's option must
/// have a row on the Graphics options screen: a job ends by putting back
/// the options it started with, and only those rows are put back
/// (`settings::RESTORE`), so another option would outlive the job. A
/// variant's shader folder needs a server that reads its shaders from
/// `KJK_SHADER_DIR`.
fn runnable_here(job: &Job) -> Result<(), String> {
    for variant in &job.variants {
        if let Some(dir) = &variant.shaders {
            crate::shader_checks::folders_usable(dir)
                .map_err(|error| format!("variant {}: {error}", variant.name))?;
        }
        for key in variant.options.keys() {
            if !ui::screens::graphics::keys().any(|row| row == key) {
                return Err(format!(
                    "variant {}: {key} is not on the Graphics options screen",
                    variant.name
                ));
            }
        }
    }
    Ok(())
}

/// The settings that turn off a group of effects when they are off.
const MASTER_SWITCHES: &[&str] = &["KJK_PHASE5", "KJK_RT", "KJK_PHASE6"];

/// Whether a setting's value turns its effect off, as `EnvOverrides` reads
/// it.
fn is_off(value: &str) -> bool {
    let value = value.trim();
    value.eq_ignore_ascii_case("off") || value == "0" || value.eq_ignore_ascii_case("false")
}

/// `base` with every field that differs between `before` and `after` taken
/// from `after`. `base` is what the run showed (the area's look file
/// changes some of it); `before` and `after` are what the options and the
/// settings make of it before and after a switch.
fn merge(base: VisualSettings, before: VisualSettings, after: VisualSettings) -> VisualSettings {
    let mut out = base;
    macro_rules! take {
        ($($field:ident),*) => {$(
            if before.$field != after.$field {
                out.$field = after.$field;
            }
        )*};
    }
    take!(
        tonemap,
        bloom_strength,
        exposure_bias,
        dark_room_light,
        pbr,
        pbr_specular,
        ao_quality,
        ao_strength,
        contact_shadows,
        modern_water,
        ssr_quality,
        ssr_strength,
        volumetrics_quality,
        volumetrics_strength,
        soft_particles,
        rt_direct,
        rt_gi,
        rt_gi_strength,
        rt_reflections,
        overlay_key
    );
    out
}

enum Phase {
    /// Waiting for the world and the warm-up.
    Loading {
        frames: u32,
    },
    Idle,
    Running(Box<Running>),
}

struct Running {
    job: Job,
    file: PathBuf,
    started: Instant,
    blocks: Vec<Block>,
    next: usize,
    step: Step,
    /// The variant in place (`None` before the first and after the last).
    variant: Option<usize>,
    view: Option<usize>,
    /// What the run showed when the job started, the game's options then,
    /// and the visual settings those options gave then.
    baseline: VisualSettings,
    baseline_options: BTreeMap<String, String>,
    baseline_from_options: VisualSettings,
    /// Whether this job changed the game's options.
    options_changed: bool,
    done: Vec<BlockResult>,
    failed: BTreeMap<String, usize>,
    shots: Vec<String>,
    shot_taken: Vec<(usize, usize)>,
    failed_before: usize,
    /// Whether the job is putting the run back as it found it.
    restoring: bool,
    /// Why the job stopped before its last block: it failed, or its client
    /// went away. The run is put back as it was all the same.
    stopped: Option<String>,
    /// When the client was last checked.
    checked: Instant,
}

enum Step {
    /// About to start the next block.
    Next,
    /// Travelling to the job's area.
    Area(Travel),
    /// The camera moved: frames left before the view counts as settled.
    ViewSettle(u32),
    /// Photo mode, off since last frame, goes on at a photo view's camera.
    PhotoOn(usize),
    /// The options were asked for; frames left before they are in place.
    Options(u32),
    /// A variant was put in place: frames since, and frames in a row with
    /// no pipeline compiling.
    Switching {
        since: Instant,
        frames: u32,
        ready: u32,
    },
    /// Frames left to let pass.
    Settle(u32),
    /// A screenshot is on its way.
    Shot(Arc<AtomicBool>, Instant),
    /// Recording a block: frames left. Its frames first run as in the game,
    /// under `tag`, for the frame, main and render times. Then they run
    /// again one at a time under `gpu`, for the GPU times: when frames
    /// overlap on the GPU, a pass's interval also holds the next frame's
    /// work.
    Record {
        tag: u64,
        gpu: Option<u64>,
        left: u32,
    },
    /// Waiting for the block's readings to come back.
    Drain {
        tag: u64,
        gpu: Option<u64>,
        since: Instant,
    },
}

/// A module being installed: whether the world went away yet, and frames
/// since it came back with no pipeline compiling.
struct Travel {
    since: Instant,
    left: bool,
    warm: u32,
}

impl Travel {
    fn new() -> Travel {
        Travel {
            since: Instant::now(),
            left: false,
            warm: 0,
        }
    }

    /// True once the world is up again and warm.
    fn arrived(&mut self, world: bool, waiting: usize) -> bool {
        if !world {
            self.left = true;
            self.warm = 0;
            return false;
        }
        // A request the game has not taken yet leaves the world up.
        if !self.left && self.since.elapsed() < Duration::from_secs(20) {
            return false;
        }
        if waiting == 0 {
            self.warm += 1;
        }
        self.warm >= WARM_FRAMES
    }
}

#[derive(Resource)]
struct Server {
    folder: PathBuf,
    phase: Phase,
    next_tag: u64,
    last_status: Option<Instant>,
    last_poll: Option<Instant>,
    /// When the server last became idle.
    idle_since: Option<Instant>,
}

impl Server {
    fn new(folder: PathBuf) -> Server {
        Server {
            folder,
            phase: Phase::Loading { frames: 0 },
            next_tag: 1,
            last_status: None,
            last_poll: None,
            idle_since: None,
        }
    }
}

/// What a running job reaches of the world.
#[derive(bevy::ecs::system::SystemParam)]
struct Reach<'w> {
    tag: ResMut<'w, Tag>,
    main: ResMut<'w, MainSamples>,
    shared: Res<'w, Shared>,
    states: Res<'w, console::States>,
    camera: ResMut<'w, console::CameraRequest>,
    module: ResMut<'w, console::ModuleRequest>,
    visual: ResMut<'w, VisualSettings>,
    settings: Res<'w, crate::settings::Settings>,
    area_visual: Option<Res<'w, crate::visual_settings::AreaVisual>>,
    intents: ResMut<'w, crate::ui_view::UiIntents>,
    shaders: ResMut<'w, Assets<Shader>>,
    step_time: ResMut<'w, bevy::time::TimeUpdateStrategy>,
    target: Option<Res<'w, console::CaptureTarget>>,
    scene: Option<ResMut<'w, crate::scene::SceneContent>>,
    flora_redraw: ResMut<'w, crate::grass::FloraRedraw>,
    photo: Option<ResMut<'w, crate::photo_mode::PhotoMode>>,
}

impl Reach<'_> {
    /// What the options, the area's look file and the `KJK_*` overrides
    /// make of the visual settings now.
    fn options_visual(&self) -> VisualSettings {
        let area = (self.area_visual.as_deref().copied())
            .unwrap_or_else(crate::visual_settings::AreaVisual::default);
        self.settings.visual_settings_in(&area)
    }

    fn waiting(&self) -> usize {
        self.shared.0.waiting.load(Ordering::Acquire)
    }

    fn failed(&self) -> usize {
        self.shared.0.failed.load(Ordering::Acquire)
    }

    fn up(&self) -> bool {
        self.states.0.get("world").copied().unwrap_or(false)
    }

    fn module(&self) -> Option<String> {
        self.scene
            .as_ref()
            .map(|scene| crate::warmup::module_of(&scene.0.name))
    }

    fn graphics_options(&self) -> BTreeMap<String, String> {
        self.settings
            .values_shown()
            .into_iter()
            .filter(|(key, _)| key.starts_with("display."))
            .collect()
    }
}

fn serve(
    mut server: ResMut<Server>,
    mut world: Reach,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let server = &mut *server;
    match &mut server.phase {
        Phase::Loading { frames } => {
            if !world.up() {
                *frames = 0;
            } else if world.waiting() == 0 {
                *frames += 1;
            }
            if *frames >= WARM_FRAMES {
                info!("perf server: ready");
                server.phase = Phase::Idle;
                let module = world.module();
                write_status(&server.folder, "idle", json!({ "area": module }));
            } else {
                status_every_second(server, "loading", json!({}));
            }
        }
        Phase::Idle => {
            *world.tag = Tag::default();
            std::thread::sleep(IDLE_SLEEP);
            let module = world.module();
            status_every_second(server, "idle", json!({ "area": module }));
            let idle = server.idle_since.get_or_insert_with(Instant::now).elapsed();
            if idle_limit().is_some_and(|limit| idle > limit) {
                info!("perf server: idle for {} s, so it ends", idle.as_secs());
                write_status(&server.folder, "stopped", json!({}));
                exit.write(AppExit::Success);
                return;
            }
            if server
                .last_poll
                .is_some_and(|at| at.elapsed() < Duration::from_millis(400))
            {
                return;
            }
            server.last_poll = Some(Instant::now());
            let Some(file) = next_job(&server.folder) else {
                return;
            };
            if !client_alive(&file) {
                warn!(
                    "perf server: {} has no live client, so it is dropped",
                    file.display()
                );
                let _ = std::fs::remove_file(&file);
                return;
            }
            let running = file.with_extension("running");
            if std::fs::rename(&file, &running).is_err() {
                return;
            }
            let name = file
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(String::new);
            let job = std::fs::read_to_string(&running)
                .map_err(|error| error.to_string())
                .and_then(|text| serde_json::from_str::<Job>(&text).map_err(|e| e.to_string()))
                .map(|mut job| {
                    job.name = name.clone();
                    job
                });
            let job = match job {
                Ok(job) if job.quit => {
                    let result = JobResult {
                        ok: true,
                        job: name.clone(),
                        ..JobResult::default()
                    };
                    write_result(&server.folder, &name, &result);
                    let _ = std::fs::remove_file(&running);
                    write_status(&server.folder, "stopped", json!({}));
                    info!("perf server: quit");
                    exit.write(AppExit::Success);
                    return;
                }
                Ok(job) => job.check().and_then(|()| runnable_here(&job)).map(|()| job),
                Err(error) => Err(error),
            };
            let job = match job {
                Ok(job) => job,
                Err(error) => {
                    warn!("perf server: job {name} refused: {error}");
                    let result = JobResult {
                        ok: false,
                        error: Some(error),
                        job: name.clone(),
                        ..JobResult::default()
                    };
                    write_result(&server.folder, &name, &result);
                    let _ = std::fs::remove_file(&running);
                    return;
                }
            };
            info!("perf server: job {name} starts");
            world.shared.0.missed.store(0, Ordering::Relaxed);
            *world.step_time = match job.clock {
                Clock::Step => bevy::time::TimeUpdateStrategy::ManualDuration(
                    Duration::from_secs_f64(1.0 / 60.0),
                ),
                Clock::Frozen => bevy::time::TimeUpdateStrategy::ManualDuration(Duration::ZERO),
                Clock::Run => bevy::time::TimeUpdateStrategy::Automatic,
            };
            let blocks = if job.pictures {
                perf_job::plan_pictures(job.views.len(), job.variants.len())
            } else {
                plan(job.views.len(), job.variants.len(), job.blocks)
            };
            let step = match &job.area {
                Some(area) if world.module().as_deref() != Some(area.as_str()) => {
                    world.module.failed = None;
                    world.module.pending = Some((area.clone(), None));
                    Step::Area(Travel::new())
                }
                _ => Step::Next,
            };
            let baseline_from_options = world.options_visual();
            server.idle_since = None;
            server.phase = Phase::Running(Box::new(Running {
                file: running,
                started: Instant::now(),
                blocks,
                next: 0,
                step,
                variant: None,
                view: None,
                baseline: *world.visual,
                baseline_options: world.graphics_options(),
                baseline_from_options,
                options_changed: false,
                done: Vec::new(),
                failed: BTreeMap::new(),
                shots: Vec::new(),
                shot_taken: Vec::new(),
                failed_before: world.failed(),
                restoring: false,
                stopped: None,
                checked: Instant::now(),
                job,
            }));
        }
        Phase::Running(run) => {
            let folder = server.folder.clone();
            let progress = json!({
                "job": run.job.name,
                "block": run.next,
                "blocks": run.blocks.len(),
                "seconds": run.started.elapsed().as_secs(),
                "area": world.module(),
            });
            if run.stopped.is_none() && run.checked.elapsed() > Duration::from_secs(1) {
                run.checked = Instant::now();
                if !client_alive(&run.file.with_extension("json")) {
                    stop_job(run, "its client went away (cancelled or dead)".into());
                }
            }
            let finished = match advance(
                run,
                &mut server.next_tag,
                &mut world,
                &mut commands,
                &folder,
            ) {
                Ok(finished) => finished,
                Err(error) if !run.restoring => {
                    stop_job(run, error);
                    false
                }
                Err(error) => {
                    // Putting the run back failed too: the run is no longer
                    // what jobs expect, so it ends, and the next client
                    // starts a fresh one.
                    error!(
                        "perf server: job {} could not put the run back: {error}",
                        run.job.name
                    );
                    let result = JobResult {
                        ok: false,
                        error: Some(format!(
                            "{}; then putting the server back failed ({error}), so it ended",
                            run.stopped.clone().unwrap_or_else(String::new)
                        )),
                        job: run.job.name.clone(),
                        ..JobResult::default()
                    };
                    write_result(&folder, &run.job.name, &result);
                    let _ = std::fs::remove_file(&run.file);
                    write_status(&folder, "stopped", json!({}));
                    exit.write(AppExit::error());
                    return;
                }
            };
            if finished && let Some(why) = run.stopped.clone() {
                warn!("perf server: job {} stopped: {why}", run.job.name);
                let result = JobResult {
                    ok: false,
                    error: Some(why),
                    job: run.job.name.clone(),
                    ..JobResult::default()
                };
                write_result(&folder, &run.job.name, &result);
                let _ = std::fs::remove_file(&run.file);
                *world.tag = Tag::default();
                *world.step_time = bevy::time::TimeUpdateStrategy::Automatic;
                server.phase = Phase::Idle;
                let module = world.module();
                write_status(&folder, "idle", json!({ "area": module }));
            } else if finished {
                let result = JobResult {
                    ok: true,
                    error: None,
                    job: run.job.name.clone(),
                    seconds: run.started.elapsed().as_secs(),
                    clock: run.job.clock.name().into(),
                    blocks: std::mem::take(&mut run.done),
                    pipelines_failed: run.failed.clone(),
                    frames_over_pass_limit: world.shared.0.missed.swap(0, Ordering::Relaxed),
                    screenshots: run.shots.clone(),
                    timer: world
                        .shared
                        .0
                        .timer
                        .lock()
                        .map(|t| t.clone())
                        .unwrap_or_else(|_| String::new()),
                    adapter: world
                        .shared
                        .0
                        .adapter
                        .lock()
                        .map(|a| a.clone())
                        .unwrap_or_else(|_| String::new()),
                    machine: String::new(),
                };
                write_result(&folder, &run.job.name, &result);
                let _ = std::fs::remove_file(&run.file);
                *world.tag = Tag::default();
                *world.step_time = bevy::time::TimeUpdateStrategy::Automatic;
                info!(
                    "perf server: job {} done in {} s",
                    run.job.name,
                    run.started.elapsed().as_secs()
                );
                server.phase = Phase::Idle;
                let module = world.module();
                write_status(&folder, "idle", json!({ "area": module }));
            } else {
                status_every_second(server, "busy", progress);
            }
        }
    }
}

/// The settings `variant` runs with: its own, and every setting that
/// overrides an option the options now differ in from the job's start.
fn overrides(
    variant: Option<&Variant>,
    baseline: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> BTreeMap<String, Option<String>> {
    overrides_from(variant, baseline, now, |key| std::env::var(key).ok())
}

/// `overrides`, with the environment read through `env`.
fn overrides_from(
    variant: Option<&Variant>,
    baseline: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
    env: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, Option<String>> {
    let changed = |option: &str| baseline.get(option) != now.get(option);
    let mut out: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (option, settings) in OPTION_SETTINGS {
        if changed(option) {
            for setting in *settings {
                out.insert((*setting).to_string(), None);
            }
        }
    }
    // A master switch that was off kept every effect under it off. Lifting
    // it for one option must not turn the others on, so each of the others
    // is turned off by its own setting instead.
    for master in MASTER_SWITCHES {
        let lifted = out.contains_key(*master);
        if !lifted || !env(master).as_deref().is_some_and(is_off) {
            continue;
        }
        for (option, settings) in OPTION_SETTINGS {
            if !changed(option) && settings.contains(master) {
                out.insert(settings[0].to_string(), Some("off".into()));
            }
        }
    }
    if let Some(variant) = variant {
        for (key, value) in &variant.settings {
            out.insert(key.clone(), Some(value.clone()));
        }
    }
    out
}

/// Puts `variant` in place (or the run's own state, for `None`): its
/// shaders, its options and its settings. Gives the step that follows.
fn put_in_place(
    run: &mut Running,
    variant: Option<usize>,
    world: &mut Reach,
) -> Result<Step, String> {
    // Pipelines that failed before this switch, in the area's load or under
    // another variant, are not this variant's.
    run.failed_before = world.failed();
    let chosen = variant.map(|index| &run.job.variants[index]);
    let dir = chosen.and_then(|variant| variant.shaders.as_deref());
    let changed = crate::shader_checks::use_folder(dir, &mut world.shaders)?;
    if !changed.is_empty() {
        info!("perf server: compiling {}", changed.join(", "));
    }
    let empty = BTreeMap::new();
    let options = chosen.map_or(&empty, |variant| &variant.options);
    // The options go back to the job's start first, then the variant's are
    // set, as the Graphics options screen would set them.
    if run.options_changed || !options.is_empty() {
        let back = serde_json::to_string(&run.baseline_options).unwrap_or_else(|_| String::new());
        world
            .intents
            .0
            .push(Intent::Setting(crate::settings::RESTORE.into(), back));
        for (key, value) in preset_first(options) {
            world
                .intents
                .0
                .push(Intent::Setting(key.clone(), value.clone()));
        }
        run.options_changed = !options.is_empty();
        return Ok(Step::Options(2));
    }
    Ok(settle_settings(run, variant, world))
}

/// `options` in the order they must be set. A preset sets many options at
/// once, so it comes first, and the options a variant names beside it
/// change the preset's values instead of being overwritten by them.
fn preset_first(options: &BTreeMap<String, String>) -> impl Iterator<Item = (&String, &String)> {
    let preset = options.get_key_value(PRESET_KEY);
    preset
        .into_iter()
        .chain(options.iter().filter(|(key, _)| key.as_str() != PRESET_KEY))
}

/// The option a variant's `preset=NAME` becomes.
const PRESET_KEY: &str = "display.preset";

/// Once the options are in place: the settings, then the wait for
/// pipelines.
fn settle_settings(run: &mut Running, variant: Option<usize>, world: &mut Reach) -> Step {
    let chosen = variant.map(|index| &run.job.variants[index]);
    let now = world.graphics_options();
    crate::live_env::set(overrides(chosen, &run.baseline_options, &now));
    let after = world.options_visual();
    *world.visual = merge(run.baseline, run.baseline_from_options, after);
    if reload_area_data(world)
        && let Some(module) = world.module()
    {
        // The photo camera is put in place again once the area is back.
        run.view = None;
        world.module.failed = None;
        world.module.pending = Some((module, None));
        return Step::Area(Travel::new());
    }
    Step::Switching {
        since: Instant::now(),
        frames: 0,
        ready: 0,
    }
}

/// The area's remaster files read again (`area_data`), once a variant's
/// settings are in place: a file changed since the last variant, or a
/// setting names another file (`KJK_FLORA_VARIANT`). A change of the flora
/// alone places the plants again in the loaded area
/// (`viewer::rebuild_flora`). True when another change needs the area
/// loaded again.
fn reload_area_data(world: &mut Reach) -> bool {
    let Some(scene) = world.scene.as_mut() else {
        return false;
    };
    // Read through `bypass_change_detection`, so the scene is not spawned
    // again.
    let loaded = &mut scene.bypass_change_detection().0;
    let mut data = (*loaded.area_data).clone();
    let changed = data.reload();
    if changed.is_empty() {
        return false;
    }
    info!("perf server: the area's files changed: {}", changed.names());
    if !changed.only_flora() {
        return true;
    }
    loaded.area_data = Arc::new(data);
    match crate::viewer::rebuild_flora(loaded) {
        Ok(()) => {
            world.flora_redraw.0 += 1;
            false
        }
        Err(why) => {
            warn!("perf server: the flora was not placed again ({why}), so the area loads again");
            true
        }
    }
}

/// Moves a running job on by one frame. True when it is done.
fn advance(
    run: &mut Running,
    next_tag: &mut u64,
    world: &mut Reach,
    commands: &mut Commands,
    folder: &Path,
) -> Result<bool, String> {
    if let Some(why) = world.module.failed.take() {
        return Err(format!("the area did not load: {why}"));
    }
    let block = run.blocks.get(run.next).copied();
    let timer = block.is_some_and(|block| run.job.variants[block.variant].timer);
    // Settle frames are drawn as the block's frames are, timer and all.
    let settle_tag = Tag {
        id: 0,
        timer,
        serial: false,
    };
    let waiting = world.waiting();
    let up = world.up();
    match &mut run.step {
        Step::Area(travel) => {
            *world.tag = settle_tag;
            if travel.arrived(up, waiting) {
                // The new area's look file tunes the visual settings, so
                // what the run shows starts from them.
                run.baseline = *world.visual;
                run.baseline_from_options = world.options_visual();
                run.step = Step::Next;
            } else if travel.since.elapsed() > PIPELINE_LIMIT {
                return Err("the area took over 300 s to load".into());
            }
        }
        Step::Next => {
            let Some(block) = block else {
                // Every block is done: put the run back as it was.
                if !run.restoring {
                    run.restoring = true;
                    run.variant = None;
                    if let Some(photo) = world.photo.as_deref_mut() {
                        photo.script(&["off"]);
                        photo.script(&["own", "show"]);
                        photo.set_quiet(false);
                    }
                    run.step = put_in_place(run, None, world)?;
                    return Ok(false);
                }
                return Ok(true);
            };
            if run.view != Some(block.view)
                && (run.job.views[block.view].photo || run.job.views[block.view].own)
            {
                // Photo mode turns off this frame and, for a photo camera,
                // on at the camera the next (`Step::PhotoOn`): it takes a
                // new camera only while off.
                let view = &run.job.views[block.view];
                if let Some(photo) = world.photo.as_deref_mut() {
                    photo.script(&["off"]);
                    photo.script(&[
                        "own",
                        if view.own || view.show_own {
                            "show"
                        } else {
                            "hide"
                        },
                    ]);
                    photo.set_quiet(true);
                }
                run.view = Some(block.view);
                *world.tag = settle_tag;
                run.step = if view.own {
                    Step::ViewSettle(run.job.view_settle)
                } else {
                    Step::PhotoOn(block.view)
                };
                return Ok(false);
            }
            if run.view != Some(block.view) {
                let from_photo = run
                    .view
                    .is_some_and(|view| run.job.views[view].photo || run.job.views[view].own);
                if from_photo && let Some(photo) = world.photo.as_deref_mut() {
                    photo.script(&["off"]);
                    photo.script(&["own", "show"]);
                    photo.set_quiet(false);
                }
                let c = &run.job.views[block.view].camera;
                world.camera.0 = Some(console::CameraPose {
                    position: [c[0], c[1], c[2]],
                    yaw: c[3],
                    pitch: c[4],
                    fov: c.get(5).copied(),
                });
                run.view = Some(block.view);
                *world.tag = settle_tag;
                run.step = Step::ViewSettle(run.job.view_settle);
                return Ok(false);
            }
            if run.variant != Some(block.variant) {
                run.variant = Some(block.variant);
                *world.tag = settle_tag;
                run.step = put_in_place(run, Some(block.variant), world)?;
                return Ok(false);
            }
            *world.tag = settle_tag;
            run.step = Step::Settle(run.job.settle.min(10));
        }
        Step::PhotoOn(view) => {
            *world.tag = settle_tag;
            let words: Vec<String> = std::iter::once("on".to_string())
                .chain(run.job.views[*view].camera.iter().map(f32::to_string))
                .collect();
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            if let Some(photo) = world.photo.as_deref_mut()
                && !photo.script(&words)
            {
                return Err(format!(
                    "photo mode refused the camera of view {}",
                    run.job.views[*view].name
                ));
            }
            run.step = Step::ViewSettle(run.job.view_settle);
        }
        Step::ViewSettle(left) => {
            *world.tag = settle_tag;
            if *left == 0 {
                run.step = Step::Next;
            } else {
                *left -= 1;
            }
        }
        Step::Options(left) => {
            *world.tag = settle_tag;
            if *left > 0 {
                *left -= 1;
            } else {
                run.step = settle_settings(run, run.variant, world);
            }
        }
        Step::Switching {
            since,
            frames,
            ready,
        } => {
            *world.tag = settle_tag;
            *frames += 1;
            *ready = if waiting == 0 { *ready + 1 } else { 0 };
            let done = *frames >= SWITCH_FRAMES && *ready >= READY_FRAMES;
            if done || since.elapsed() > PIPELINE_LIMIT {
                if !done {
                    warn!("perf server: {waiting} pipelines still compiling after 300 s");
                }
                let failed = world.failed();
                if let Some(variant) = run.variant
                    && failed > run.failed_before
                {
                    let name = run.job.variants[variant].name.clone();
                    let entry = run.failed.entry(name.clone()).or_default();
                    *entry = (*entry).max(failed - run.failed_before);
                    warn!(
                        "perf server: variant {name}: {} pipelines failed to compile",
                        failed - run.failed_before
                    );
                }
                run.step = if run.restoring {
                    Step::Next
                } else {
                    Step::Settle(run.job.settle)
                };
            }
        }
        Step::Settle(left) => {
            *world.tag = settle_tag;
            if *left > 0 {
                *left -= 1;
                return Ok(false);
            }
            let Some(block) = block else {
                run.step = Step::Next;
                return Ok(false);
            };
            if (run.job.screenshots || run.job.pictures) && world.target.is_none() {
                return Err("nothing renders in this run, so it takes no pictures".into());
            }
            let variant = &run.job.variants[block.variant];
            let key = (block.view, block.variant);
            if (run.job.screenshots || run.job.pictures)
                && !run.shot_taken.contains(&key)
                && let Some(target) = world.target.as_deref()
            {
                run.shot_taken.push(key);
                let dir = folder.join("results").join(&run.job.name);
                let _ = std::fs::create_dir_all(&dir);
                let name = format!("{}-{}", run.job.views[block.view].name, variant.name);
                let path = dir.join(format!("{name}.png"));
                let done = Arc::new(AtomicBool::new(false));
                let flag = done.clone();
                // Saved as the console's `screenshot` saves it.
                let mut save = console::save_unorm_too(path);
                let shot = match target {
                    console::CaptureTarget::PrimaryWindow => Screenshot::primary_window(),
                    console::CaptureTarget::Image(handle) => Screenshot::image(handle.clone()),
                };
                commands
                    .spawn(shot)
                    .observe(move |captured: On<ScreenshotCaptured>| {
                        save(captured);
                        flag.store(true, Ordering::Release);
                    });
                run.shots.push(name);
                run.step = Step::Shot(done, Instant::now());
                return Ok(false);
            }
            let id = *next_tag;
            *next_tag += 1;
            *world.tag = Tag {
                id,
                timer: false,
                serial: false,
            };
            run.step = Step::Record {
                tag: id,
                gpu: None,
                left: run.job.frames,
            };
        }
        Step::Shot(done, since) => {
            *world.tag = settle_tag;
            if !done.load(Ordering::Acquire) && since.elapsed() > Duration::from_secs(10) {
                return Err("a picture was not written within 10 s".into());
            }
            if done.load(Ordering::Acquire) {
                if run.job.pictures {
                    // A pictures job records no frames: the next block.
                    run.next += 1;
                    run.step = Step::Next;
                } else {
                    // Let the frames after the capture settle again.
                    run.step = Step::Settle(10);
                }
            }
        }
        Step::Record { tag: id, gpu, left } => {
            *left -= 1;
            if *left > 0 {
                *world.tag = match *gpu {
                    None => Tag {
                        id: *id,
                        timer: false,
                        serial: false,
                    },
                    Some(gpu) => Tag {
                        id: gpu,
                        timer: true,
                        serial: true,
                    },
                };
            } else if gpu.is_none() && timer {
                let gpu = *next_tag;
                *next_tag += 1;
                *world.tag = Tag {
                    id: gpu,
                    timer: true,
                    serial: true,
                };
                run.step = Step::Record {
                    tag: *id,
                    gpu: Some(gpu),
                    left: run.job.frames,
                };
            } else {
                *world.tag = settle_tag;
                run.step = Step::Drain {
                    tag: *id,
                    gpu: *gpu,
                    since: Instant::now(),
                };
            }
        }
        Step::Drain {
            tag: id,
            gpu: gpu_id,
            since,
        } => {
            *world.tag = settle_tag;
            let id = *id;
            let gpu_id = gpu_id.unwrap_or(id);
            let Some(block) = block else {
                run.step = Step::Next;
                return Ok(false);
            };
            let frames = run.job.frames as usize;
            let shared = &world.shared.0;
            let rendered = shared
                .render
                .lock()
                .map_or(0, |render| render.get(&id).map_or(0, Vec::len));
            let timed = shared
                .gpu
                .lock()
                .map_or(0, |gpu| gpu.get(&gpu_id).map_or(0, Vec::len));
            let enough = rendered >= frames && (!timer || timed >= frames);
            if !(enough && since.elapsed() > Duration::from_millis(200))
                && since.elapsed() < Duration::from_millis(2500)
            {
                return Ok(false);
            }
            let gpu = shared
                .gpu
                .lock()
                .ok()
                .and_then(|mut gpu| gpu.remove(&gpu_id))
                .unwrap_or_else(Vec::new);
            // The one-at-a-time frames' own CPU times are not kept.
            if gpu_id != id {
                let main = &mut *world.main;
                for samples in [&mut main.wall, &mut main.main, &mut main.main_cpu] {
                    samples.remove(&gpu_id);
                }
                for samples in [&shared.render, &shared.render_cpu] {
                    if let Ok(mut samples) = samples.lock() {
                        samples.remove(&gpu_id);
                    }
                }
            }
            let render = shared
                .render
                .lock()
                .ok()
                .and_then(|mut render| render.remove(&id))
                .unwrap_or_else(Vec::new);
            let render_cpu = shared
                .render_cpu
                .lock()
                .ok()
                .and_then(|mut render| render.remove(&id))
                .unwrap_or_else(Vec::new);
            let mut passes: BTreeMap<String, PassSums> = BTreeMap::new();
            for frame in &gpu {
                for (label, exclusive, own, count) in &frame.passes {
                    let sums = passes.entry(label.clone()).or_default();
                    sums.exclusive += exclusive;
                    sums.own += own;
                    sums.count += count;
                }
            }
            run.done.push(BlockResult {
                view: run.job.views[block.view].name.clone(),
                variant: run.job.variants[block.variant].name.clone(),
                round: block.round,
                wall: world.main.wall.remove(&id).unwrap_or_else(Vec::new),
                main: world.main.main.remove(&id).unwrap_or_else(Vec::new),
                main_cpu: world.main.main_cpu.remove(&id).unwrap_or_else(Vec::new),
                render,
                render_cpu,
                busy: gpu.iter().map(|frame| frame.busy as f32).collect(),
                span: gpu.iter().map(|frame| frame.span as f32).collect(),
                passes,
                dropped: gpu.iter().map(|frame| frame.dropped.len() as u32).sum(),
                untimed: shared
                    .untimed
                    .lock()
                    .ok()
                    .and_then(|mut untimed| untimed.remove(&gpu_id))
                    .unwrap_or_else(BTreeMap::new),
                dropped_passes: {
                    let mut by_label: BTreeMap<String, u32> = BTreeMap::new();
                    for label in gpu.iter().flat_map(|frame| &frame.dropped) {
                        *by_label.entry(label.clone()).or_default() += 1;
                    }
                    by_label
                },
            });
            run.next += 1;
            run.step = Step::Next;
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// Files.

/// How long a client may go without touching its job's heartbeat file.
const CLIENT_SILENCE: Duration = Duration::from_secs(15);

/// Whether the client of the job file `job` (`<name>.json`) is still
/// there: it touches `<name>.alive` every second while it waits.
fn client_alive(job: &Path) -> bool {
    std::fs::metadata(job.with_extension("alive"))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|touched| touched.elapsed().ok())
        .is_some_and(|silence| silence < CLIENT_SILENCE)
}

/// Stops a job before its last block: the blocks left are skipped, and the
/// run is put back as it was before the result says why.
fn stop_job(run: &mut Running, why: String) {
    warn!("perf server: job {} stops: {why}", run.job.name);
    run.stopped = Some(why);
    run.next = run.blocks.len();
    run.step = Step::Next;
}

/// The oldest job file waiting, by name.
fn next_job(folder: &Path) -> Option<PathBuf> {
    let mut jobs: Vec<PathBuf> = std::fs::read_dir(folder.join("jobs"))
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    jobs.sort();
    jobs.into_iter().next()
}

/// Writes `value` to `path` through a temporary file, so a reader never
/// sees half of it.
fn write_atomically(path: &Path, value: &impl serde::Serialize) {
    let temporary = path.with_extension("tmp");
    let text = serde_json::to_string(value).unwrap_or_else(|_| String::new());
    if let Err(error) = std::fs::write(&temporary, text) {
        warn!("perf server: {} not written: {error}", temporary.display());
        return;
    }
    // On Windows a rename can fail for a moment while the client reads the
    // file it replaces.
    let mut last = Ok(());
    for _ in 0..20 {
        last = std::fs::rename(&temporary, path);
        if last.is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if let Err(error) = last {
        warn!("perf server: {} not written: {error}", path.display());
    }
}

fn write_result(folder: &Path, name: &str, value: &JobResult) {
    write_atomically(&folder.join("results").join(format!("{name}.json")), value);
}

fn write_status(folder: &Path, state: &str, detail: serde_json::Value) {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    write_atomically(
        &folder.join("status.json"),
        &json!({
            "state": state,
            "pid": std::process::id(),
            "at": now,
            "detail": detail,
        }),
    );
}

fn status_every_second(server: &mut Server, state: &str, detail: serde_json::Value) {
    if server
        .last_status
        .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    {
        return;
    }
    server.last_status = Some(Instant::now());
    write_status(&server.folder, state, detail);
}
