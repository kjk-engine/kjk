//! The data of mods that only the host keeps, beside their small values (`crate::kv`): the
//! campaign tables, and where the system of each mod is.
//!
//! None of it goes to the other players. A snapshot of the host has it, and so has a save.

use sim_core::DecodeError;
use sim_core::systems::{Cursor, Job, SystemState, Work};
use sim_core::tables::{Table, Tables};
use sim_core::wire::{ByteReader, Writer};

/// What the host keeps for the mods.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModData {
    pub tables: Tables,
    /// Where the systems are that have something to go on with, sorted by the mods' ids.
    pub systems: Vec<SystemState>,
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

impl ModData {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.systems.is_empty()
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u16(self.tables.filled().count() as u16);
        for table in self.tables.filled() {
            out.string(table.mod_id());
            out.string(table.name());
            out.bytes(&table.digest(hash));
            let mut rows = Vec::with_capacity(table.bytes() as usize + 8 * table.len() as usize);
            table.encode(&mut rows);
            out.section(&rows);
        }
        self.encode_systems(out);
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
        Ok(Self { tables, systems })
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
