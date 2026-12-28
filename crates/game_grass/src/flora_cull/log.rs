//! A test (`KJK_FLORA_LOG`): every `EVERY` frames, what each pass drew of
//! the shaped grass, read back from the draws' arguments. For each view and
//! pass it gives the plants and triangles the cull kept in the patches the
//! pass drew, the most corners the vertex shader ran for, the plants and triangles those patches held whole and padded
//! to their longest shape (what the flora drew before the cull), and the
//! draws issued.

use std::any::TypeId;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use bevy::core_pipeline::core_3d::AlphaMask3d;
use bevy::core_pipeline::prepass::AlphaMask3dPrepass;
use bevy::pbr::Shadow;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoder, MapMode,
};
use bevy::render::renderer::RenderDevice;

use super::{ARGS_BYTES, CullCpu, CullGpu, MOST_VIEWS};

/// The frames between two counts.
const EVERY: u64 = 60;
/// The passes counted: the prepass, the main pass and the shadow cascades.
const PASSES: usize = 3;
const PASS_NAMES: [&str; PASSES] = ["prepass", "main pass", "shadow"];

/// Whether `KJK_FLORA_LOG` is set.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KJK_FLORA_LOG").is_some())
}

/// For each view and pass since the last count: the draws issued, and
/// which patches were drawn (one bit a patch).
#[derive(Default)]
pub(super) struct Issued {
    patches: usize,
    words: usize,
    draws: Vec<AtomicU32>,
    drawn: Vec<AtomicU64>,
}

impl Issued {
    pub(super) fn new(patches: usize) -> Issued {
        let words = patches.div_ceil(64);
        Issued {
            patches,
            words,
            // The hanging leaves' draws after all others.
            draws: (0..2 * MOST_VIEWS * PASSES)
                .map(|_| AtomicU32::new(0))
                .collect(),
            drawn: (0..MOST_VIEWS * PASSES * words)
                .map(|_| AtomicU64::new(0))
                .collect(),
        }
    }

    pub(super) fn patches(&self) -> usize {
        self.patches
    }

    /// Counts the patch `patch` drawn with `draws` draws in the phase `P`
    /// of the view `view`.
    pub(super) fn add<P: 'static>(&self, view: u32, patch: u32, draws: u32, hangs: bool) {
        if !on() {
            return;
        }
        let pass = if TypeId::of::<P>() == TypeId::of::<AlphaMask3dPrepass>() {
            0
        } else if TypeId::of::<P>() == TypeId::of::<AlphaMask3d>() {
            1
        } else if TypeId::of::<P>() == TypeId::of::<Shadow>() {
            2
        } else {
            return;
        };
        let at = view as usize * PASSES + pass;
        let draws_at = at + usize::from(hangs) * MOST_VIEWS * PASSES;
        if let Some(count) = self.draws.get(draws_at) {
            count.fetch_add(draws, Ordering::Relaxed);
        }
        let word = at * self.words + patch as usize / 64;
        if let Some(bits) = self.drawn.get(word) {
            bits.fetch_or(1 << (patch % 64), Ordering::Relaxed);
        }
    }

    fn take(&self) -> (Vec<u32>, Vec<u64>) {
        (
            self.draws
                .iter()
                .map(|c| c.swap(0, Ordering::Relaxed))
                .collect(),
            self.drawn
                .iter()
                .map(|c| c.swap(0, Ordering::Relaxed))
                .collect(),
        )
    }
}

/// A count under way: the arguments copied in one frame, read back in a
/// later one.
#[derive(Default)]
pub(super) struct CullLog {
    frames: u64,
    copied: Option<Copied>,
    busy: Arc<AtomicBool>,
}

struct Copied {
    buffer: Buffer,
    views: Vec<&'static str>,
    vertices: Vec<u32>,
    /// Each list's most corners the vertex shader runs for per plant.
    corners: Vec<u32>,
    /// Per patch: its first list, its lists, its plants, its longest
    /// shape's vertices, and whether they are hanging leaves.
    patches: Vec<(u32, u32, u32, u32, bool)>,
    words: usize,
}

/// After the cull's dispatch: the arguments copied every `EVERY` frames,
/// and read back and logged the frame after, with what the frame of the
/// copy drew.
pub(super) fn after_cull(
    gpu: &CullGpu,
    cpu: &CullCpu,
    device: &RenderDevice,
    encoder: &mut CommandEncoder,
    log: &mut CullLog,
) {
    if !on() {
        return;
    }
    log.frames += 1;
    if let Some(copied) = log.copied.take() {
        let issued = gpu.issued.take();
        let busy = log.busy.clone();
        let read = copied.buffer.clone();
        let mapped = copied.buffer.clone();
        mapped.slice(..).map_async(MapMode::Read, move |result| {
            if result.is_ok()
                && let Ok(data) = read.slice(..).get_mapped_range()
            {
                report(&copied, &issued, &data);
            }
            read.unmap();
            busy.store(false, Ordering::Release);
        });
        return;
    }
    if !log.frames.is_multiple_of(EVERY) || log.busy.load(Ordering::Acquire) {
        return;
    }
    let Some(dynamics) = &gpu.dynamics else {
        return;
    };
    let bytes = u64::from(gpu.views) * gpu.lists.len() as u64 * ARGS_BYTES;
    if bytes == 0 {
        return;
    }
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("flora_cull_log"),
        size: bytes,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    encoder.copy_buffer_to_buffer(&dynamics.args, 0, &buffer, 0, bytes);
    gpu.issued.take();
    let mut patches = vec![(0, 0, 0, 0, false); cpu.patches.len()];
    for (entity, block) in &cpu.patches {
        if let Some(lists) = gpu.patch_of.get(entity) {
            patches[lists.index as usize] = (
                lists.first,
                lists.count,
                block.plants.len() as u32,
                block.longest,
                block.hangs,
            );
        }
    }
    log.busy.store(true, Ordering::Release);
    log.copied = Some(Copied {
        buffer,
        views: gpu.view_names.clone(),
        vertices: gpu.lists.iter().map(|list| list.vertices).collect(),
        corners: gpu.lists.iter().map(|list| list.corners).collect(),
        patches,
        words: gpu.issued.words,
    });
}

/// One line per view and pass that drew: the plants and triangles the cull
/// kept in the patches the pass drew, against those patches' plants and
/// padded triangles, and the draws issued.
fn report(copied: &Copied, (draws, drawn): &(Vec<u32>, Vec<u64>), data: &[u8]) {
    let lists = copied.vertices.len();
    let word = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    let kinds = copied
        .views
        .iter()
        .enumerate()
        .flat_map(|view| [(view, false), (view, true)]);
    for ((view, name), hangs) in kinds {
        for (pass, pass_name) in PASS_NAMES.iter().enumerate() {
            let at = view * PASSES + pass;
            let issued = draws
                .get(at + usize::from(hangs) * MOST_VIEWS * PASSES)
                .copied()
                .unwrap_or(0);
            if issued == 0 {
                continue;
            }
            let (mut kept, mut kept_triangles, mut kept_corners) = (0u64, 0u64, 0u64);
            let (mut whole, mut padded) = (0u64, 0u64);
            for (patch, &(first, count, plants, longest, own)) in copied.patches.iter().enumerate()
            {
                let bits = drawn
                    .get(at * copied.words + patch / 64)
                    .copied()
                    .unwrap_or(0);
                if own != hangs || bits & (1 << (patch % 64)) == 0 {
                    continue;
                }
                whole += u64::from(plants);
                padded += u64::from(plants) * u64::from(longest) / 3;
                for list in first as usize..(first + count) as usize {
                    let plants = u64::from(word((view * lists + list) * ARGS_BYTES as usize + 4));
                    kept += plants;
                    kept_triangles += plants * u64::from(copied.vertices[list]) / 3;
                    kept_corners += plants * u64::from(copied.corners[list]);
                }
            }
            let what = if hangs { "leaf" } else { "flora" };
            info!(
                "{what} cull: {name} {view} {pass_name}: {kept} plants and {kept_triangles} triangles drawn, at most {kept_corners} corners shaded, before {whole} plants and {padded} triangles, {issued} draws"
            );
        }
    }
}
