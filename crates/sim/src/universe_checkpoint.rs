//! A universe between two ticks, for a host that saves while the game goes on.
//!
//! [`Universe::checkpoint`] copies what a save needs, and that is fast, because most of it is
//! shared. [`Checkpoint::finish`] turns the copy into the bytes of a save. This takes longer, so
//! a host does it on another thread.
//!
//! A database keeps the parts of a save in rows ([`RowKey`]), so that it writes only what is
//! different from the last time ([`UniverseHead::changes`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use sim_core::tables::{Table, Tables};
use sim_core::universe::CellFrame;
use sim_core::{CellId, DecodeError};

use crate::cell_world::{CellSources, CellState};
use crate::handoff::HandoffMarks;
use crate::script::{CampaignScriptState, CellScriptState, State};
use crate::universe::Universe;
use crate::universe_io::{CellParts, UniverseHead};
use crate::universe_stash::{IncrementalStash, StashedCellEntry};
use crate::wire::{Reader, Writer};

/// A copy of a universe as it is between two ticks.
#[derive(Debug, Clone)]
pub struct Checkpoint {
    head: UniverseHead,
    campaign: CampaignScriptState,
    cells: Vec<(CellId, CellFrame, CellSources, CellState)>,
}

impl Checkpoint {
    /// The last tick that is in it.
    pub fn tick(&self) -> u64 {
        self.head.tick
    }

    pub fn time_ms(&self) -> u64 {
        self.head.time_ms
    }

    /// The universe with this cell alone, which is then its first one.
    pub(crate) fn alone(mut self, cell: CellId) -> Self {
        self.cells.retain(|(id, ..)| *id == cell);
        self.head.primary_cell = cell;
        self.head.stashed = IncrementalStash::default();
        self
    }

    /// Writes the cells and the scripts of the campaign as a save has them.
    pub fn finish(self) -> UniverseHead {
        let mut head = self.head;
        let campaign = State::join_campaign_cell(self.campaign, CellScriptState::default());
        let mut scripts = Writer::default();
        campaign.encode(&mut scripts);
        head.campaign_scripts_bytes = scripts.0;
        for (id, frame, sources, state) in self.cells {
            head.active_cells
                .insert(id, CellParts::new(id, frame, sources, &state));
        }
        head
    }
}

impl Universe {
    /// Copies what a save needs. What the cells changed since the last tick reaches the
    /// campaign first.
    pub fn checkpoint(&mut self) -> Checkpoint {
        self.merge_cells();
        let frames = self.frames().clone();
        let mut cells = Vec::new();
        for id in self.active_cell_ids() {
            let frame = (frames.get(&id).copied()).unwrap_or_else(|| CellFrame::root(id));
            if let Some(cell) = self.cell_mut(id) {
                cells.push((id, frame, cell.sources(), cell.state()));
            }
        }
        Checkpoint {
            head: self.bare_head(),
            campaign: self.campaign().scripts.clone(),
            cells,
        }
    }
}

/// One part of a saved universe, which a database keeps in a row of its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowKey {
    /// The clock, the frames, the campaign and everything else that no other row has.
    Head,
    /// An active cell with everybody and everything in it.
    Cell(CellId),
    /// A cell that does not run now.
    Stored(CellId),
    /// A row of a campaign table of a mod. The value is what the mod wrote.
    Table {
        mod_id: Arc<str>,
        table: Arc<str>,
        key: Vec<u8>,
    },
}

impl RowKey {
    /// The word for the kind of the row, as a database can name a table of its own.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Cell(_) => "cell",
            Self::Stored(_) => "stored_cell",
            Self::Table { .. } => "mod_table",
        }
    }

    pub fn encode(&self, out: &mut Writer) {
        match self {
            Self::Head => out.u8(0),
            Self::Cell(cell) => {
                out.u8(1);
                out.u32(cell.0);
            }
            Self::Stored(cell) => {
                out.u8(2);
                out.u32(cell.0);
            }
            Self::Table { mod_id, table, key } => {
                out.u8(3);
                out.string(mod_id);
                out.string(table);
                out.section(key);
            }
        }
    }

    pub fn decode(input: &mut sim_core::wire::ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Head,
            1 => Self::Cell(CellId(input.u32()?)),
            2 => Self::Stored(CellId(input.u32()?)),
            3 => Self::Table {
                mod_id: input.string()?.into(),
                table: input.string()?.into(),
                key: input.section()?.to_vec(),
            },
            _ => return Err(input.invalid("kind of a row", at)),
        })
    }
}

/// The rows of a universe.
pub type Rows = BTreeMap<RowKey, Arc<[u8]>>;

/// A row that is new or different, or that is gone.
pub type RowChange = (RowKey, Option<Arc<[u8]>>);

/// What a database has of a universe already.
#[derive(Debug, Clone, Default)]
pub struct Written {
    /// The hashes of the rows, without those of tables.
    digests: BTreeMap<RowKey, [u8; 32]>,
    tables: Tables,
}

impl UniverseHead {
    /// What the universe remembers of its handoffs.
    pub fn handoffs(&self) -> &HandoffMarks {
        &self.space.handoffs
    }

    /// The rows that a database with `written` has to change, and what it has afterwards.
    pub fn changes(&self, written: &Written) -> (Vec<RowChange>, Written) {
        let mut now = Written {
            digests: BTreeMap::new(),
            tables: self.mod_tables.clone(),
        };
        let mut changes: Vec<RowChange> = Vec::new();
        let mut row = |key: RowKey, digest: [u8; 32], bytes: &dyn Fn() -> Vec<u8>| {
            if written.digests.get(&key) != Some(&digest) {
                changes.push((key.clone(), Some(bytes().into())));
            }
            now.digests.insert(key, digest);
        };
        let mut main = Writer::default();
        self.encode_main(&mut main);
        let digest = *blake3::hash(&main.0).as_bytes();
        row(RowKey::Head, digest, &|| main.0.clone());
        for (id, parts) in &self.active_cells {
            row(RowKey::Cell(*id), parts.digest, &|| parts.encode());
        }
        for (id, entry) in self.stashed.iter() {
            let mut out = Writer::default();
            entry.encode_wire(&mut out);
            let digest = *blake3::hash(&out.0).as_bytes();
            row(RowKey::Stored(*id), digest, &|| out.0.clone());
        }
        let gone = |key: &&RowKey| !now.digests.contains_key(*key);
        changes.extend((written.digests.keys().filter(gone)).map(|key| (key.clone(), None)));
        table_changes(&written.tables, &self.mod_tables, &mut changes);
        (changes, now)
    }

    /// Puts a universe together from all its rows. The second part is for [`Self::changes`].
    pub fn from_rows(rows: &Rows) -> Result<(Self, Written), DecodeError> {
        const FORMAT: &str = "rows of a universe";
        let main = rows.get(&RowKey::Head).map_or(&[][..], |bytes| bytes);
        let mut input = Reader::new(FORMAT, main);
        let mut head = Self::decode_main(&mut input)?;
        input.finish()?;
        let mut tables: Vec<Table> = Vec::new();
        let mut digests = BTreeMap::new();
        for (row, bytes) in rows {
            let mut digest = || {
                let digest = *blake3::hash(bytes).as_bytes();
                digests.insert(row.clone(), digest);
            };
            let mut input = Reader::new(FORMAT, bytes);
            match row {
                RowKey::Head => digest(),
                RowKey::Cell(id) => {
                    let parts = CellParts::decode(bytes)?;
                    if parts.cell_id != *id {
                        return Err(input.invalid("cell (it is in the row of another one)", 0));
                    }
                    digests.insert(row.clone(), parts.digest);
                    head.active_cells.insert(*id, parts);
                }
                RowKey::Stored(id) => {
                    digest();
                    let entry = StashedCellEntry::decode_wire(&mut input)?;
                    if entry.cell_id != *id {
                        return Err(input.invalid("cell (it is in the row of another one)", 0));
                    }
                    input.finish()?;
                    head.stashed.insert(entry);
                }
                RowKey::Table { mod_id, table, key } => {
                    let is_it =
                        |last: &Table| last.mod_id() == &**mod_id && last.name() == &**table;
                    if !tables.last().is_some_and(is_it) {
                        tables.push(Table::new(mod_id, table));
                    }
                    let is_kept = tables.last_mut().is_some_and(|last| last.keep(key, bytes));
                    if !is_kept {
                        return Err(input.invalid("row of a campaign table", 0));
                    }
                }
            }
        }
        for table in tables {
            // The rows are sorted by the mod and the name of the table.
            head.mod_tables.push_kept(table);
        }
        let written = Written {
            digests,
            tables: head.mod_tables.clone(),
        };
        Ok((head.checked(&Reader::new(FORMAT, &[]))?, written))
    }
}

fn table_changes(before: &Tables, now: &Tables, changes: &mut Vec<RowChange>) {
    let row = |table: &Table, key: &[u8], value: Option<&[u8]>| {
        let key = RowKey::Table {
            mod_id: table.mod_id().into(),
            table: table.name().into(),
            key: key.to_vec(),
        };
        (key, value.map(Arc::from))
    };
    for table in now.filled() {
        match before.named(table.mod_id(), table.name()) {
            Some(old) => changes.extend(
                (table.changes(old).into_iter()).map(|(key, value)| row(table, key, value)),
            ),
            None => changes.extend(
                table
                    .from(&[])
                    .map(|(key, value)| row(table, key, Some(value))),
            ),
        }
    }
    for old in before.filled() {
        let is_there = (now.named(old.mod_id(), old.name())).is_some_and(|table| !table.is_empty());
        if !is_there {
            changes.extend(old.from(&[]).map(|(key, _)| row(old, key, None)));
        }
    }
}
