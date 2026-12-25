//! The data of mods that only the host keeps, beside their small values (`crate::kv`): the
//! campaign tables, where the system of each mod is, and the events that only some of the mods
//! have heard.
//!
//! None of it goes to the other players. A snapshot of the host has it, and so has a save.

use sim_core::cold_cx::DeferredModEvent;
use sim_core::systems::{Cursor, Job, SystemState, Work};
use sim_core::tables::{Table, Tables};
use sim_core::wire::{ByteReader, Writer};
use sim_core::{CellId, DecodeError};

/// What the host keeps for the mods.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModData {
    pub tables: Tables,
    /// Where the systems are that have something to go on with, sorted by the mods' ids.
    pub systems: Vec<SystemState>,
    /// The events that only some of the mods have heard, sorted by their cells.
    pub heard: Vec<Heard>,
}

/// An event that some of the mods heard before the fuel of the tick was used up. It waits in the
/// cell, and the other mods hear it before every other event of the next tick. A cell has at most
/// one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    pub cell: CellId,
    /// The event's fields with the same names. No other event of the cell has the same ones.
    pub tick: u64,
    pub emitter_priority: i32,
    pub emitter_mod_index: u32,
    pub sequence: u32,
    /// How many of the hooks for events are done with it, in the order in which they run.
    pub hooks: u32,
}

impl Heard {
    pub fn new(cell: CellId, event: &DeferredModEvent, hooks: u32) -> Self {
        Self {
            cell,
            tick: event.tick,
            emitter_priority: event.emitter_priority,
            emitter_mod_index: event.emitter_mod_index,
            sequence: event.sequence,
            hooks,
        }
    }

    pub fn is(&self, event: &DeferredModEvent) -> bool {
        *self == Self::new(self.cell, event, self.hooks)
    }
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

/// The campaign tables with all their rows.
pub fn encode_tables(tables: &Tables, out: &mut Writer) {
    out.u16(tables.filled().count() as u16);
    for table in tables.filled() {
        out.string(table.mod_id());
        out.string(table.name());
        out.bytes(&table.digest(hash));
        let mut rows = Vec::with_capacity(table.bytes() as usize + 8 * table.len() as usize);
        table.encode(&mut rows);
        out.section(&rows);
    }
}

/// Reads what [`encode_tables`] wrote.
pub fn decode_tables(input: &mut ByteReader<'_>) -> Result<Tables, DecodeError> {
    let mut tables = Tables::default();
    for _ in 0..input.u16()? {
        let at = input.at();
        let (mod_id, name) = (input.string()?, input.string()?);
        let digest: [u8; 32] = cut(input)?;
        let table = Table::decode(&mod_id, &name, input.section()?)
            .filter(|table| table.digest(hash) == digest && !table.is_empty())
            .ok_or_else(|| input.invalid("campaign table", at))?;
        if !tables.push_kept(table) {
            return Err(input.invalid("order of the campaign tables", at));
        }
    }
    Ok(tables)
}

impl ModData {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.systems.is_empty() && self.heard.is_empty()
    }

    /// Takes out the event that some mods have heard in `cell`.
    pub fn take_heard(&mut self, cell: CellId) -> Option<Heard> {
        let at = self.heard.iter().position(|heard| heard.cell == cell)?;
        Some(self.heard.remove(at))
    }

    pub fn put_heard(&mut self, heard: Heard) {
        self.take_heard(heard.cell);
        let at = (self.heard).partition_point(|other| other.cell < heard.cell);
        self.heard.insert(at, heard);
    }

    /// Changes `heard` as a cell changed it from `base` to `cell`.
    pub fn merge_heard(&mut self, base: &[Heard], cell: &[Heard]) {
        for gone in base.iter().filter(|heard| !cell.contains(heard)) {
            self.take_heard(gone.cell);
        }
        for new in cell.iter().filter(|heard| !base.contains(heard)) {
            self.put_heard(*new);
        }
    }

    pub fn encode(&self, out: &mut Writer) {
        encode_tables(&self.tables, out);
        self.encode_systems(out);
        self.encode_heard(out);
    }

    fn encode_heard(&self, out: &mut Writer) {
        out.u16(self.heard.len() as u16);
        for heard in &self.heard {
            out.u32(heard.cell.0);
            out.u64(heard.tick);
            out.u32(heard.emitter_priority as u32);
            out.u32(heard.emitter_mod_index);
            out.u32(heard.sequence);
            out.u32(heard.hooks);
        }
    }

    fn encode_systems(&self, out: &mut Writer) {
        out.u16(self.systems.len() as u16);
        for state in &self.systems {
            out.string(&state.mod_id);
            match &state.job {
                None => out.u8(0),
                Some(job) => {
                    out.u8(1);
                    out.u32(match job.work {
                        Work::Period => 0,
                        Work::Skip { seconds } => seconds,
                    });
                    out.bytes(&job.cursor);
                    out.u32(job.calls);
                }
            }
            out.u32(state.owed);
            out.u64(state.since);
            out.bytes(&state.cursor);
            out.u32(state.skipped_s);
        }
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let tables = decode_tables(input)?;
        let mut systems: Vec<SystemState> = Vec::new();
        for _ in 0..input.u16()? {
            let at = input.at();
            let mod_id = input.string()?;
            if systems.last().is_some_and(|last| last.mod_id >= mod_id) {
                return Err(input.invalid("order of the systems", at));
            }
            let job = match input.u8()? {
                0 => None,
                1 => Some(Job {
                    work: match input.u32()? {
                        0 => Work::Period,
                        seconds => Work::Skip { seconds },
                    },
                    cursor: cut(input)?,
                    calls: input.u32()?,
                }),
                _ => return Err(input.invalid("job of a system", at)),
            };
            systems.push(SystemState {
                mod_id,
                job,
                owed: input.u32()?,
                since: input.u64()?,
                cursor: cut::<{ size_of::<Cursor>() }>(input)?,
                skipped_s: input.u32()?,
            });
        }
        let mut heard: Vec<Heard> = Vec::new();
        for _ in 0..input.u16()? {
            let at = input.at();
            let next = Heard {
                cell: CellId(input.u32()?),
                tick: input.u64()?,
                emitter_priority: input.u32()? as i32,
                emitter_mod_index: input.u32()?,
                sequence: input.u32()?,
                hooks: input.u32()?,
            };
            if heard.last().is_some_and(|last| last.cell >= next.cell) {
                return Err(input.invalid("order of the events that some mods heard", at));
            }
            heard.push(next);
        }
        Ok(Self {
            tables,
            systems,
            heard,
        })
    }

    /// The hash of all of it. A table whose pages did not change is not hashed again.
    pub fn digest(&self) -> [u8; 32] {
        let mut out = Writer::default();
        for table in self.tables.filled() {
            out.string(table.mod_id());
            out.string(table.name());
            out.bytes(&table.digest(hash));
        }
        self.encode_systems(&mut out);
        self.encode_heard(&mut out);
        hash(&out.0)
    }
}

fn cut<const N: usize>(input: &mut ByteReader<'_>) -> Result<[u8; N], DecodeError> {
    let at = input.at();
    let bytes = input.take(N)?;
    bytes
        .try_into()
        .map_err(|_| input.invalid("bytes of a mod's data", at))
}
