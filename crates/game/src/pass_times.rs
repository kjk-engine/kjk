//! The GPU time of single passes, measured when `KJK_PASS_TIMES=1` is set.
//!
//! Bevy's render diagnostics (`KJK_GPU_TIMES=1`) write their timestamps
//! inside command encoders. wgpu does not offer that on Apple's GPUs, which
//! take timestamps only at the boundaries of a pass. So on a Mac those
//! diagnostics measure no pass at all. Here a pass that asks for it
//! (`PassTimes::pairs`) is given timestamp writes at its own start and end.
//!
//! Apple's GPUs start a pass before the passes it depends on have finished,
//! so a pass's own start timestamp also counts the time it waited. So a pass
//! that is timed is preceded by a one-thread compute pass that reads one
//! texel of the pass's input (`PassTimes::tie`). That pass ends only once
//! the input is drawn. The pass's time is then taken from the end of that
//! pass to the end of the pass's own last pass ("tied" in the log).
//!
//! Each frame's timestamps are resolved into a buffer of one of a few slots
//! and read back a few frames later. Every 300 readings the log gives each
//! pass's mean GPU time over the frames that had a reading. It gives the
//! tied time, the sum of the pass's own start-to-end times, and the time
//! from the start of its first pass to the end of its last.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, MapMode, WgpuFeatures,
};
use bevy::render::renderer::{
    PendingCommandBuffers, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue,
};
use bevy::render::{Render, RenderApp, RenderSystems};

/// Frames whose timestamps can be on their way back at once.
const SLOTS: usize = 6;
/// Timestamp pairs one frame can write.
const PAIRS: u32 = 48;
/// Readings a logged mean is taken over. A frame is read only while a slot
/// is free, so a slow frame rate reads fewer than every frame.
const WINDOW: u32 = 300;

const FREE: u8 = 0;
const RECORDED: u8 = 1;
const READING: u8 = 2;

/// Whether this run measures its passes.
pub(crate) fn wanted() -> bool {
    std::env::var("KJK_PASS_TIMES").is_ok_and(|value| value == "1")
}

pub(crate) struct PassTimesPlugin;

impl Plugin for PassTimesPlugin {
    fn build(&self, app: &mut App) {
        if !wanted() {
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(Render, read_back.in_set(RenderSystems::Cleanup))
            .add_systems(
                RenderGraph,
                (
                    begin.in_set(RenderGraphSystems::Begin),
                    resolve
                        .after(RenderGraphSystems::Render)
                        .before(RenderGraphSystems::Submit),
                ),
            );
    }

    fn finish(&self, app: &mut App) {
        if !wanted() {
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let device = render_app.world().resource::<RenderDevice>();
        if !device.features().contains(WgpuFeatures::TIMESTAMP_QUERY) {
            warn!("pass times: the device takes no timestamps");
            return;
        }
        let device = device.clone();
        let period_ns = f64::from(
            render_app
                .world()
                .resource::<RenderQueue>()
                .get_timestamp_period(),
        );
        info!("pass times: enabled (timestamp period {period_ns:.3} ns)");
        render_app.insert_resource(PassTimes(Mutex::new(Inner {
            device,
            period_ns,
            slots: Vec::new(),
            current: None,
            totals: Arc::new(Mutex::new(Totals::default())),
            tie: None,
        })));
    }
}

/// The render world's pass timer. A pass asks it for timestamp pairs.
#[derive(Resource)]
pub(crate) struct PassTimes(Mutex<Inner>);

impl Drop for PassTimes {
    fn drop(&mut self) {
        if let Ok(inner) = self.0.lock() {
            let _ = inner.device.poll(wgpu::PollType::wait_indefinitely());
            if let Ok(mut totals) = inner.totals.lock()
                && totals.frames > 0
            {
                log_totals(&mut totals);
            }
        }
    }
}

/// Where a pass writes its timestamps: the query set, the index of its
/// first query, and how many pairs it has from there. The query before the
/// first is the tie pass's (`PassTimes::tie`).
pub(crate) struct Pairs {
    pub set: wgpu::QuerySet,
    pub first: u32,
    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub count: u32,
}

const TIE_SHADER: &str = "
@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> sink: vec4<f32>;
@compute @workgroup_size(1) fn tie() { sink = textureLoad(frame, vec2<i32>(0, 0), 0); }
";

/// The tie pass's pipeline and the buffer it writes into.
struct Tie {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    sink: Buffer,
}

impl Pairs {
    /// The timestamp writes of a render pass, for the pair `pair`.
    pub(crate) fn render(&self, pair: u32) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(self.first + pair * 2),
            end_of_pass_write_index: Some(self.first + pair * 2 + 1),
        }
    }
}

struct Inner {
    device: RenderDevice,
    period_ns: f64,
    slots: Vec<Slot>,
    current: Option<usize>,
    totals: Arc<Mutex<Totals>>,
    tie: Option<Tie>,
}

struct Slot {
    set: wgpu::QuerySet,
    resolved: Buffer,
    read: Buffer,
    state: Arc<AtomicU8>,
    used: u32,
    /// Each pass's name, its first pair and its pairs.
    passes: Vec<(&'static str, u32, u32)>,
    /// The timestamps this slot read last time, to drop a reading whose
    /// timestamps were not written again.
    last: Arc<Mutex<Vec<u64>>>,
}

#[derive(Default)]
struct Totals {
    /// Per pass: the ms from the tie pass's end to its last end, the sum of
    /// its passes' ms, the ms from its first start to its last end, and the
    /// frames read.
    passes: HashMap<&'static str, (f64, f64, f64, u32)>,
    /// Per pass made of several passes: each part's ms and the frames read.
    parts: HashMap<(&'static str, u32), (f64, u32)>,
    frames: u32,
}

impl PassTimes {
    /// Timestamp pairs for `count` passes of the pass named `name` this
    /// frame, or `None` when the frame has no room or is not timed.
    pub(crate) fn pairs(&self, name: &'static str, count: u32) -> Option<Pairs> {
        let mut inner = self.0.lock().ok()?;
        let index = inner.current?;
        let slot = &mut inner.slots[index];
        // One more pair: the tie pass writes the second query of the first.
        if slot.used + count + 1 > PAIRS {
            return None;
        }
        let first = slot.used + 1;
        slot.used += count + 1;
        slot.passes.push((name, first, count));
        Some(Pairs {
            set: slot.set.clone(),
            first: first * 2,
            count,
        })
    }

    /// Records the tie pass of `pairs`: one thread that reads a texel of
    /// `input`, which ends once `input` is drawn.
    pub(crate) fn tie(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        input: &wgpu::TextureView,
        pairs: &Pairs,
    ) {
        let Ok(mut inner) = self.0.lock() else {
            return;
        };
        let render_device = inner.device.clone();
        let device = render_device.wgpu_device().clone();
        let tie = inner.tie.get_or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("pass_times_tie"),
                source: wgpu::ShaderSource::Wgsl(TIE_SHADER.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("pass_times_tie"),
                layout: None,
                module: &module,
                entry_point: Some("tie"),
                compilation_options: default(),
                cache: None,
            });
            Tie {
                layout: pipeline.get_bind_group_layout(0),
                pipeline,
                sink: render_device.create_buffer(&BufferDescriptor {
                    label: Some("pass_times_tie"),
                    size: 16,
                    usage: BufferUsages::STORAGE,
                    mapped_at_creation: false,
                }),
            }
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pass_times_tie"),
            layout: &tie.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(input),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: tie.sink.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("pass_times_tie"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &pairs.set,
                beginning_of_pass_write_index: Some(pairs.first - 2),
                end_of_pass_write_index: Some(pairs.first - 1),
            }),
        });
        pass.set_pipeline(&tie.pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }

    /// Gives back the pairs a pass did not use: `used` of the last pairs
    /// asked for by `name` were written.
    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn used(&self, name: &'static str, used: u32) {
        let Ok(mut inner) = self.0.lock() else {
            return;
        };
        let Some(index) = inner.current else {
            return;
        };
        let slot = &mut inner.slots[index];
        if let Some(pass) = slot.passes.iter_mut().rev().find(|pass| pass.0 == name) {
            pass.2 = pass.2.min(used);
        }
    }
}

fn begin(times: Option<Res<PassTimes>>) {
    let Some(times) = times else {
        return;
    };
    let Ok(mut inner) = times.0.lock() else {
        return;
    };
    inner.current = None;
    let free = inner
        .slots
        .iter()
        .position(|slot| slot.state.load(Ordering::Acquire) == FREE);
    let index = match free {
        Some(index) => index,
        None if inner.slots.len() < SLOTS => {
            let device = inner.device.clone();
            let bytes = u64::from(PAIRS) * 2 * 8;
            inner.slots.push(Slot {
                set: device
                    .wgpu_device()
                    .create_query_set(&wgpu::QuerySetDescriptor {
                        label: Some("pass_times"),
                        ty: wgpu::QueryType::Timestamp,
                        count: PAIRS * 2,
                    }),
                resolved: device.create_buffer(&BufferDescriptor {
                    label: Some("pass_times_resolved"),
                    size: bytes,
                    usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                read: device.create_buffer(&BufferDescriptor {
                    label: Some("pass_times_read"),
                    size: bytes,
                    usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(FREE)),
                used: 0,
                passes: Vec::new(),
                last: Arc::new(Mutex::new(Vec::new())),
            });
            inner.slots.len() - 1
        }
        None => return,
    };
    let slot = &mut inner.slots[index];
    slot.used = 0;
    slot.passes.clear();
    inner.current = Some(index);
}

fn resolve(times: Option<Res<PassTimes>>, mut pending: ResMut<PendingCommandBuffers>) {
    let Some(times) = times else {
        return;
    };
    let Ok(mut inner) = times.0.lock() else {
        return;
    };
    let Some(index) = inner.current.take() else {
        return;
    };
    let device = inner.device.clone();
    let slot = &mut inner.slots[index];
    if slot.used == 0 {
        return;
    }
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("pass_times"),
    });
    encoder.resolve_query_set(&slot.set, 0..slot.used * 2, &slot.resolved, 0);
    encoder.copy_buffer_to_buffer(
        &slot.resolved,
        0,
        &slot.read,
        0,
        u64::from(slot.used) * 2 * 8,
    );
    pending.push([encoder.finish()]);
    slot.state.store(RECORDED, Ordering::Release);
}

fn read_back(times: Option<Res<PassTimes>>) {
    let Some(times) = times else {
        return;
    };
    let device = {
        let Ok(inner) = times.0.lock() else {
            return;
        };
        let period_ns = inner.period_ns;
        for slot in &inner.slots {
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
            let totals = inner.totals.clone();
            let passes = slot.passes.clone();
            let used = slot.used;
            slot.read.slice(..).map_async(MapMode::Read, move |result| {
                match result {
                    Ok(()) => {
                        let stamps: Option<Vec<u64>> =
                            read.slice(..).get_mapped_range().ok().map(|data| {
                                (0..used as usize * 2)
                                    .map(|at| {
                                        u64::from_le_bytes(
                                            data[at * 8..at * 8 + 8].try_into().expect("8 bytes"),
                                        )
                                    })
                                    .collect()
                            });
                        read.unmap();
                        if let (Some(stamps), Ok(mut last), Ok(mut totals)) =
                            (stamps, last.lock(), totals.lock())
                        {
                            add(&mut totals, &passes, &stamps, &last, period_ns);
                            *last = stamps;
                        }
                    }
                    Err(error) => warn!("pass times: map_async failed: {error}"),
                }
                state.store(FREE, Ordering::Release);
            });
        }
        inner.device.clone()
    };
    let _ = device.poll(wgpu::PollType::Poll);
}

fn log_totals(totals: &mut Totals) {
    let window = totals.frames;
    if totals.passes.is_empty() && totals.parts.is_empty() {
        warn!("pass times: 0 kept readings over {window} frames");
        *totals = Totals::default();
        return;
    }
    let mut names: Vec<_> = totals.passes.iter().collect();
    names.sort_by_key(|(name, _)| **name);
    for (name, (tied, sum, span, frames)) in names {
        let count = f64::from((*frames).max(1));
        info!(
            "pass times: {name} tied {:.3} ms, own passes {:.3} ms, first start to last end {:.3} ms, over {} of {} readings",
            tied / count,
            sum / count,
            span / count,
            frames,
            window,
        );
    }
    let mut parts: Vec<_> = totals.parts.iter().collect();
    parts.sort_by_key(|(key, _)| **key);
    for ((name, part), (sum, frames)) in parts {
        info!(
            "pass times: {name} part {part} {:.3} ms over {frames} frames",
            sum / f64::from((*frames).max(1)),
        );
    }
    *totals = Totals::default();
}

/// Adds one frame's readings, and logs the means every `WINDOW` frames.
fn add(
    totals: &mut Totals,
    passes: &[(&'static str, u32, u32)],
    stamps: &[u64],
    last: &[u64],
    period_ns: f64,
) {
    let ms = |ticks: u64| ticks as f64 * period_ns / 1.0e6;
    for &(name, first, count) in passes {
        let mut sum = 0.0;
        let mut start = u64::MAX;
        let mut end = 0;
        let mut kept = true;
        let tie = stamps.get(first as usize * 2 - 1).copied().unwrap_or(0);
        for pair in first..first + count {
            let (b, e) = (pair as usize * 2, pair as usize * 2 + 1);
            let (Some(&begin), Some(&finish)) = (stamps.get(b), stamps.get(e)) else {
                kept = false;
                break;
            };
            let stale = last.get(b) == Some(&begin) || last.get(e) == Some(&finish);
            if begin == 0 || finish <= begin || stale || ms(finish - begin) > 100.0 {
                kept = false;
                break;
            }
            sum += ms(finish - begin);
            if count > 1 {
                let part = totals.parts.entry((name, pair - first)).or_default();
                part.0 += ms(finish - begin);
                part.1 += 1;
            }
            start = start.min(begin);
            end = end.max(finish);
        }
        let tie_stale = last.get(first as usize * 2 - 1) == Some(&tie);
        if kept && count > 0 && tie != 0 && !tie_stale && tie < end {
            let entry = totals.passes.entry(name).or_default();
            entry.0 += ms(end - tie);
            entry.1 += sum;
            entry.2 += ms(end - start);
            entry.3 += 1;
        }
    }
    totals.frames += 1;
    if totals.frames == WINDOW {
        log_totals(totals);
    }
}
