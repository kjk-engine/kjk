//! Notices a frame whose drawing the graphics card lost.
//!
//! When a program hangs a Mac's graphics card, macOS restarts the card and
//! throws away the work that was on it, and other programs lose theirs too.
//! Only some of a frame's command buffers may be lost, and the ones after
//! them still run. The tonemap then finds the frame before in the texture
//! the lost pass should have drawn, tonemapped already. Tonemapping it a
//! second time showed one frame far too bright.
//!
//! So the passes that a frame cannot do without each leave a mark on the
//! card, in the command buffer of their own drawing (`DrawnMarks::leave`).
//! The tonemap reads the marks. When one is missing, it shows the picture as
//! it is. It wipes the marks for the next frame (`DrawnMarks::wipe`).
//!
//! The marks cover the scene's opaque pass and the reflections. The
//! reflections are the first pass that moves the frame into its other
//! texture. That texture still holds a tonemapped picture. The passes after
//! them write over linear light of the same frame. Without reflections, the
//! first such pass is another one (TAA, say), and its loss goes unnoticed.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bevy::prelude::*;
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferInitDescriptor, BufferUsages, CommandEncoder,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::view::RetainedViewEntity;

/// A pass that leaves a mark. The value is the mark's place in the buffer,
/// and `rolloff.wesl` reads the marks by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Scene = 0,
    Reflections = 1,
}

const MARK_BYTES: u64 = 4;
/// The buffer is read as one `vec4<u32>`.
pub(crate) const MARKS_BYTES: u64 = 16;

/// A view's marks. The view's passes leave them and its tonemap reads them.
#[derive(Component, Clone)]
pub struct DrawnMarks {
    marks: Buffer,
    one: Buffer,
    /// The marks this frame's passes recorded, one bit each.
    recorded: Arc<AtomicU32>,
}

impl DrawnMarks {
    fn new(device: &RenderDevice) -> Self {
        Self {
            marks: device.create_buffer(&BufferDescriptor {
                label: Some("drawn_marks"),
                size: MARKS_BYTES,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            one: device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some("drawn_mark"),
                contents: &1u32.to_le_bytes(),
                usage: BufferUsages::COPY_SRC,
            }),
            recorded: Arc::default(),
        }
    }

    /// Leaves the mark of `work`. `encoder` is the one that holds the pass's
    /// drawing, so that the card loses both or neither.
    pub fn leave(&self, encoder: &mut CommandEncoder, work: Work) {
        let at = work as u32;
        encoder.copy_buffer_to_buffer(
            &self.one,
            0,
            &self.marks,
            u64::from(at) * MARK_BYTES,
            MARK_BYTES,
        );
        self.recorded.fetch_or(1 << at, Ordering::Relaxed);
    }

    /// The marks recorded since the last call, one bit each.
    pub(crate) fn take_recorded(&self) -> u32 {
        self.recorded.swap(0, Ordering::Relaxed)
    }

    pub(crate) fn buffer(&self) -> &Buffer {
        &self.marks
    }

    /// Wipes the marks, once the tonemap has read them.
    pub(crate) fn wipe(&self, encoder: &mut CommandEncoder) {
        encoder.clear_buffer(&self.marks, 0, None);
    }
}

/// Every view's marks. They stay the same from frame to frame.
#[derive(Default)]
pub(crate) struct AllMarks(HashMap<RetainedViewEntity, DrawnMarks>);

impl AllMarks {
    pub(crate) fn prune(&mut self, live: Option<&crate::view_cache::LiveViews>) {
        crate::view_cache::prune(&mut self.0, live);
    }

    pub(crate) fn of(&mut self, view: RetainedViewEntity, device: &RenderDevice) -> DrawnMarks {
        (self.0.entry(view))
            .or_insert_with(|| DrawnMarks::new(device))
            .clone()
    }
}
