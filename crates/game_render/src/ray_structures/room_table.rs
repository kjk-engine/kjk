//! The table of the room triangles' surfaces (`rt_gi.wesl`'s
//! `rt_room_tris`), 12 bytes for each triangle.

use std::collections::BTreeMap;

use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};

use super::{RangeAllocator, STABLE_FRAMES};

/// How many triangles' rows are written into the table in one frame, for all
/// areas together. A town has 660,000, and writing them all at once would
/// stop the picture.
pub(super) const ROWS_PER_FRAME: u32 = 65_536;

/// How many triangles the table holds at first.
pub(super) const INITIAL_TRIANGLES: u32 = 131_072;

pub(super) const ROW_BYTES: u64 = 12;

/// Rows given to the table (`RoomTable::add`). They keep their place until
/// `RoomTable::remove`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RowsId(u64);

struct Kept {
    triangles: u32,
    /// The first triangle's place in the table. Rows have none while the
    /// table is full and the graphics card refuses a larger one.
    at: Option<u32>,
    written: u32,
    /// Empty once all are written.
    bytes: [Vec<u8>; 2],
}

impl Kept {
    fn readable(&self) -> bool {
        self.at.is_some() && self.written == self.triangles
    }
}

/// The table and every set of rows in it. The rows are written over several
/// frames (`advance`), and only then does a shader learn where they are
/// (`first`). The table grows on its own and keeps what is written.
pub(super) struct RoomTable {
    /// The surfaces, and the light at the corners (`ssr.wesl`), whose rows
    /// are as long.
    buffers: [Buffer; 2],
    used: RangeAllocator,
    rows: BTreeMap<RowsId, Kept>,
    next: u64,
    /// The frame on which the graphics card last refused a larger table, for
    /// want of memory or because a shader could not read all of it.
    refused: Option<u32>,
    /// Has every larger table refused, for the probe.
    #[cfg(feature = "probes")]
    pub(super) refuse: bool,
    /// How many triangles the last `advance` wrote, for the probe.
    #[cfg(feature = "probes")]
    pub(super) wrote: u32,
}

impl RoomTable {
    /// `None` when the graphics card has no memory for the table.
    pub(super) fn new(device: &RenderDevice) -> Option<RoomTable> {
        Some(RoomTable {
            buffers: make(device, INITIAL_TRIANGLES)?,
            used: RangeAllocator::new(INITIAL_TRIANGLES),
            rows: BTreeMap::new(),
            next: 0,
            refused: None,
            #[cfg(feature = "probes")]
            refuse: false,
            #[cfg(feature = "probes")]
            wrote: 0,
        })
    }

    pub(super) fn buffer(&self) -> &Buffer {
        &self.buffers[0]
    }

    pub(super) fn light(&self) -> &Buffer {
        &self.buffers[1]
    }

    pub(super) fn add(&mut self, bytes: [Vec<u8>; 2]) -> RowsId {
        let id = RowsId(self.next);
        self.next += 1;
        self.rows.insert(
            id,
            Kept {
                triangles: (bytes[0].len() as u64 / ROW_BYTES) as u32,
                at: None,
                written: 0,
                bytes,
            },
        );
        id
    }

    pub(super) fn remove(&mut self, id: RowsId) {
        if let Some(rows) = self.rows.remove(&id)
            && let Some(at) = rows.at
        {
            self.used.free(at, rows.triangles);
        }
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.used.reset();
        self.refused = None;
    }

    /// The place of the first of `id`'s triangles, once all are written.
    pub(super) fn first(&self, id: RowsId) -> Option<u32> {
        self.rows
            .get(&id)
            .filter(|rows| rows.readable())
            .and_then(|rows| rows.at)
    }

    /// Whether nothing is gained by waiting for `id`'s rows. They are
    /// written, or the graphics card has no room for them now. Those get
    /// their place later, once there is some (`advance`).
    pub(super) fn settled(&self, id: RowsId) -> bool {
        self.rows
            .get(&id)
            .is_none_or(|rows| rows.readable() || (rows.at.is_none() && self.refused.is_some()))
    }

    /// Gives rows without a place one, and writes the next
    /// `ROWS_PER_FRAME` triangles, both in the order of `order`. Rows that
    /// `order` leaves out wait. Returns whether `first` changed for any.
    pub(super) fn advance(
        &mut self,
        order: &[RowsId],
        frame: u32,
        (device, queue): (&RenderDevice, &RenderQueue),
    ) -> bool {
        let short = self.place(order);
        if short == 0 {
            self.refused = None;
        } else if self
            .refused
            .is_none_or(|refused| frame.wrapping_sub(refused) >= STABLE_FRAMES)
        {
            if self.grow(short, (device, queue)) {
                self.refused = None;
                self.place(order);
            } else {
                if self.refused.is_none() {
                    bevy::log::warn!(
                        target: "video_memory",
                        "the graphics card had no room for the surfaces of {short} room triangles, so the traced light takes them as grey until it has"
                    );
                }
                self.refused = Some(frame);
            }
        }
        let mut left = ROWS_PER_FRAME;
        let mut changed = false;
        for id in order {
            if left == 0 {
                break;
            }
            let Some(rows) = self.rows.get_mut(id) else {
                continue;
            };
            let Some(at) = rows.at.filter(|_| rows.written < rows.triangles) else {
                continue;
            };
            let end = rows.triangles.min(rows.written + left);
            let byte = |triangle: u32| u64::from(triangle) * ROW_BYTES;
            for (buffer, bytes) in self.buffers.iter().zip(&rows.bytes) {
                queue.write_buffer(
                    buffer,
                    byte(at + rows.written),
                    &bytes[byte(rows.written) as usize..byte(end) as usize],
                );
            }
            left -= end - rows.written;
            rows.written = end;
            if rows.readable() {
                rows.bytes = Default::default();
                changed = true;
            }
        }
        #[cfg(feature = "probes")]
        {
            self.wrote = ROWS_PER_FRAME - left;
        }
        changed
    }

    /// Places what fits, and returns how many triangles do not.
    fn place(&mut self, order: &[RowsId]) -> u32 {
        let mut short = 0u32;
        for id in order {
            if let Some(rows) = self.rows.get_mut(id)
                && rows.at.is_none()
            {
                rows.at = self.used.alloc(rows.triangles);
                if rows.at.is_none() {
                    short = short.saturating_add(rows.triangles);
                }
            }
        }
        short
    }

    /// Makes room for `more` triangles at the table's end. The graphics card
    /// copies what the table holds, so nothing is written again.
    fn grow(&mut self, more: u32, (device, queue): (&RenderDevice, &RenderQueue)) -> bool {
        #[cfg(feature = "probes")]
        if self.refuse {
            return false;
        }
        // A shader reads the whole table through one binding.
        let limits = device.limits();
        let most = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
            / ROW_BYTES;
        let most = u32::try_from(most).unwrap_or(u32::MAX);
        let held = self.used.capacity();
        let used = held - self.used.free_tail();
        let Some(needed) = used.checked_add(more).filter(|&needed| needed <= most) else {
            return false;
        };
        let triangles = needed.checked_next_power_of_two().unwrap_or(most).min(most);
        let Some(larger) = make(device, triangles) else {
            return false;
        };
        // The copy is submitted at once. A submit first carries out the
        // writes made before it, and the writes made after it come later.
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("ray_structures_room_tris_grow"),
        });
        for (from, to) in self.buffers.iter().zip(&larger) {
            encoder.copy_buffer_to_buffer(from, 0, to, 0, u64::from(held) * ROW_BYTES);
        }
        queue.submit([encoder.finish()]);
        self.buffers = larger;
        self.used.grow(triangles);
        true
    }

    #[cfg(feature = "probes")]
    pub(super) fn placed(&self) -> u32 {
        self.used.allocated_total()
    }
}

fn make(device: &RenderDevice, triangles: u32) -> Option<[Buffer; 2]> {
    let table = |label| {
        device.try_create_buffer(&BufferDescriptor {
            label: Some(label),
            size: u64::from(triangles) * ROW_BYTES,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    Some([
        table("ray_structures_room_tris")?,
        table("ray_structures_room_tri_light")?,
    ])
}
