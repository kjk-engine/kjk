//! Campaign tables: the large data that the systems of mods keep on the host, such as the
//! prices of an economy (`kjk.store@1`).
//!
//! A mod declares each table under `[tables.<name>]` in its `mod.toml`. The rows are sorted by
//! their keys and lie in pages of about 64 KiB. A copy of the tables, as every snapshot has
//! one, shares the pages. A page is copied when it changes while such a copy exists, so a save
//! of 32 MiB costs the simulation nothing but a list.
//!
//! How the rows are divided into pages follows from the order of the changes. Two worlds that
//! made the same changes have the same pages, and a save keeps them, so the hash of the pages
//! is the hash of the table.

use std::fmt;
use std::sync::{Arc, OnceLock};

pub use mod_abi::campaign::{
    MOST_TABLE_BYTES_OF_MOD as MOST_BYTES_OF_MOD, MOST_TABLE_VALUE_BYTES as MOST_ROW_BYTES,
    MOST_TABLES,
};

/// The most bytes of all tables of a profile.
pub const MOST_BYTES_OF_ALL: u64 = 32 << 20;

/// A page with more bytes than this is divided into two.
const PAGE_BYTES: usize = 64 * 1024;
/// Two neighbours that have together fewer bytes than this become one page.
const JOINED_BYTES: usize = PAGE_BYTES / 2;

/// What the keys of a table are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// A number, as 8 bytes with the highest one first, so that the bytes sort like the
    /// numbers.
    U64,
    /// A text of at most this many bytes.
    Text(u8),
}

impl KeyKind {
    pub fn most_bytes(self) -> usize {
        match self {
            KeyKind::U64 => 8,
            KeyKind::Text(most) => usize::from(most),
        }
    }
}

/// How long the values of a table are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowSize {
    /// Every value has exactly this many bytes.
    Fixed(u16),
    /// A value has at most this many bytes.
    Most(u16),
}

impl RowSize {
    pub fn most_bytes(self) -> usize {
        let (RowSize::Fixed(bytes) | RowSize::Most(bytes)) = self;
        usize::from(bytes)
    }
}

/// A table as a mod declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSpec {
    pub mod_id: String,
    pub name: String,
    pub key: KeyKind,
    pub value: RowSize,
    pub max_rows: u32,
}

impl TableSpec {
    /// The bytes that the table can have at most.
    pub fn most_bytes(&self) -> u64 {
        let row = self.key.most_bytes() + self.value.most_bytes();
        u64::from(self.max_rows) * row as u64
    }

    /// The number by which a mod names the table (`mod_abi::interop::method` of its name).
    pub fn number(&self) -> u32 {
        mod_abi::interop::method(&self.name)
    }
}

/// Whether the tables of a profile fit. A message names the mod that has too much.
pub fn check_specs(specs: &[TableSpec]) -> Result<(), String> {
    let mut all = 0;
    let mut ids: Vec<&str> = specs.iter().map(|spec| spec.mod_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let of_mod = || specs.iter().filter(|spec| spec.mod_id == id);
        let bytes: u64 = of_mod().map(TableSpec::most_bytes).sum();
        if bytes > MOST_BYTES_OF_MOD {
            return Err(format!(
                "The tables of the mod {id} can have {bytes} bytes together (`max_rows` times the longest key and the longest value), and a mod may have at most {MOST_BYTES_OF_MOD}."
            ));
        }
        for (nth, spec) in of_mod().enumerate() {
            let same = |other: &&TableSpec| other.number() == spec.number();
            if let Some(other) = of_mod().take(nth).find(same) {
                return Err(format!(
                    "The tables `{}` and `{}` of the mod {id} have the same number. Give one of them another name.",
                    other.name, spec.name
                ));
            }
        }
        all += bytes;
    }
    if all > MOST_BYTES_OF_ALL {
        return Err(format!(
            "The tables of all mods can have {all} bytes together, and a profile may have at most {MOST_BYTES_OF_ALL}."
        ));
    }
    Ok(())
}

/// Why a table refused a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableError {
    /// The mod has no table with this number.
    Unknown,
    /// The key does not have the form that the table declares.
    Key,
    /// The value does not have the length that the table declares.
    Value,
    /// The table has `max_rows` rows.
    Full,
    /// The context can only read.
    ReadOnly,
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TableError::Unknown => "the mod has no table with this name",
            TableError::Key => "the key does not have the form that the table declares",
            TableError::Value => "the value does not have the length that the table declares",
            TableError::Full => "the table is full",
            TableError::ReadOnly => "a table cannot change in a context that can only read",
        })
    }
}

/// Where a row lies in the bytes of its page.
#[derive(Debug, Clone, Copy)]
struct Slot {
    at: u32,
    key: u16,
    value: u16,
}

impl Slot {
    fn len(self) -> usize {
        usize::from(self.key) + usize::from(self.value)
    }
}

/// Some rows of a table, sorted by their keys.
#[derive(Debug, Default)]
struct Page {
    slots: Vec<Slot>,
    /// Each row's key and then its value. Rows that were removed or replaced leave holes.
    bytes: Vec<u8>,
    /// The bytes without the holes.
    used: usize,
    /// The hash of the rows, once somebody asked for it.
    digest: OnceLock<[u8; 32]>,
}

impl Clone for Page {
    /// The copy is made to be changed, so it has no holes and no hash.
    fn clone(&self) -> Self {
        Self::of(self.rows(0))
    }
}

impl Page {
    fn of<'a>(rows: impl Iterator<Item = (&'a [u8], &'a [u8])>) -> Self {
        let mut page = Self::default();
        for (key, value) in rows {
            let slot = page.put(key, value);
            page.slots.push(slot);
        }
        page
    }

    fn put(&mut self, key: &[u8], value: &[u8]) -> Slot {
        let at = self.bytes.len() as u32;
        self.bytes.extend_from_slice(key);
        self.bytes.extend_from_slice(value);
        self.used += key.len() + value.len();
        Slot {
            at,
            key: key.len() as u16,
            value: value.len() as u16,
        }
    }

    fn row(&self, slot: Slot) -> (&[u8], &[u8]) {
        let at = slot.at as usize;
        self.bytes[at..at + slot.len()].split_at(usize::from(slot.key))
    }

    fn rows(&self, from: usize) -> impl Iterator<Item = (&[u8], &[u8])> {
        self.slots[from..].iter().map(|slot| self.row(*slot))
    }

    fn find(&self, key: &[u8]) -> Result<usize, usize> {
        self.slots
            .binary_search_by(|slot| self.row(*slot).0.cmp(key))
    }

    /// Writes a row. Whether it is a new one.
    fn set(&mut self, key: &[u8], value: &[u8]) -> bool {
        self.digest = OnceLock::new();
        let found = self.find(key);
        if let Ok(nth) = found {
            let slot = self.slots[nth];
            if usize::from(slot.value) == value.len() {
                let at = slot.at as usize + usize::from(slot.key);
                self.bytes[at..at + value.len()].copy_from_slice(value);
                return false;
            }
            self.used -= slot.len();
        }
        if self.bytes.len() > 2 * PAGE_BYTES {
            // Too many holes. `used` counts the old row no more, but its slot is still there.
            let kept = found.ok();
            let rows = self.rows(0).enumerate();
            let rows = rows
                .map(|(nth, (key, value))| (key, if Some(nth) == kept { &[][..] } else { value }));
            let tidy = Self::of(rows);
            self.bytes = tidy.bytes;
            self.slots = tidy.slots;
        }
        let slot = self.put(key, value);
        match found {
            Ok(nth) => self.slots[nth] = slot,
            Err(nth) => self.slots.insert(nth, slot),
        }
        found.is_err()
    }

    fn remove(&mut self, nth: usize) {
        self.digest = OnceLock::new();
        self.used -= self.slots.remove(nth).len();
    }

    /// Takes the later half of the rows out, by their bytes.
    fn divide(&mut self) -> Page {
        let mut before = 0;
        let half = self.used / 2;
        let nth = (self.slots.iter())
            .position(|slot| {
                before += slot.len();
                before > half
            })
            .unwrap_or(0)
            .clamp(1, self.slots.len() - 1);
        let later = Self::of(self.rows(nth));
        self.slots.truncate(nth);
        *self = self.clone();
        later
    }

    /// The rows as a save has them. Holes leave no trace.
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.slots.len() as u32).to_le_bytes());
        for (key, value) in self.rows(0) {
            out.extend_from_slice(&(key.len() as u16).to_le_bytes());
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
            out.extend_from_slice(key);
            out.extend_from_slice(value);
        }
    }
}

/// One table with its rows.
#[derive(Debug, Clone)]
pub struct Table {
    mod_id: Arc<str>,
    name: Arc<str>,
    number: u32,
    /// What the mod declares. `None` while the mod is not in the profile. The rows then wait in
    /// the save.
    spec: Option<TableSpec>,
    pages: Arc<Vec<Arc<Page>>>,
    rows: u32,
}

impl PartialEq for Table {
    fn eq(&self, other: &Self) -> bool {
        let same_pages = Arc::ptr_eq(&self.pages, &other.pages)
            || self.pages.len() == other.pages.len()
                && (self.pages.iter().zip(other.pages.iter()))
                    .all(|(a, b)| Arc::ptr_eq(a, b) || a.rows(0).eq(b.rows(0)));
        self.mod_id == other.mod_id && self.name == other.name && same_pages
    }
}

impl Eq for Table {}

impl Table {
    pub fn new(mod_id: &str, name: &str) -> Self {
        Self {
            mod_id: mod_id.into(),
            name: name.into(),
            number: mod_abi::interop::method(name),
            spec: None,
            pages: Arc::default(),
            rows: 0,
        }
    }

    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn spec(&self) -> Option<&TableSpec> {
        self.spec.as_ref()
    }

    pub fn len(&self) -> u32 {
        self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    /// The bytes of all keys and values.
    pub fn bytes(&self) -> u64 {
        self.pages.iter().map(|page| page.used as u64).sum()
    }

    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// The page in which `key` is or would be.
    fn page_of(&self, key: &[u8]) -> usize {
        let begins = |page: &Arc<Page>| page.row(page.slots[0]).0 <= key;
        self.pages.partition_point(begins).saturating_sub(1)
    }

    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        let page = self.pages.get(self.page_of(key))?;
        let nth = page.find(key).ok()?;
        Some(page.row(page.slots[nth]).1)
    }

    /// The rows from `key` on, in the order of their keys.
    pub fn from<'a>(&'a self, key: &[u8]) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
        let first = self.page_of(key);
        let nth =
            (self.pages.get(first)).map_or(0, |page| page.find(key).unwrap_or_else(|nth| nth));
        (self.pages.iter().skip(first).enumerate())
            .flat_map(move |(at, page)| page.rows(if at == 0 { nth } else { 0 }))
    }

    fn check_key(&self, key: &[u8]) -> Result<(), TableError> {
        let spec = self.spec.as_ref().ok_or(TableError::Unknown)?;
        let fits = match spec.key {
            KeyKind::U64 => key.len() == 8,
            KeyKind::Text(most) => {
                (1..=usize::from(most)).contains(&key.len()) && std::str::from_utf8(key).is_ok()
            }
        };
        if fits { Ok(()) } else { Err(TableError::Key) }
    }

    fn check_value(&self, value: &[u8]) -> Result<(), TableError> {
        let spec = self.spec.as_ref().ok_or(TableError::Unknown)?;
        let fits = match spec.value {
            RowSize::Fixed(bytes) => value.len() == usize::from(bytes),
            RowSize::Most(bytes) => value.len() <= usize::from(bytes),
        };
        if fits { Ok(()) } else { Err(TableError::Value) }
    }

    /// Whether every row has the form that the mod declares.
    fn all_fit(&self) -> bool {
        let most = self.spec.as_ref().map_or(0, |spec| spec.max_rows);
        let fits = |(key, value): (&[u8], &[u8])| {
            self.check_key(key).is_ok() && self.check_value(value).is_ok()
        };
        self.rows <= most && self.from(&[]).all(fits)
    }

    fn set(&mut self, key: &[u8], value: &[u8]) -> Result<(), TableError> {
        self.check_key(key)?;
        self.check_value(value)?;
        let spec = self.spec.as_ref().ok_or(TableError::Unknown)?;
        if self.rows >= spec.max_rows && self.get(key).is_none() {
            return Err(TableError::Full);
        }
        self.put(key, value);
        Ok(())
    }

    /// Adds a row that a save kept. The rows must come in the order of their keys.
    pub fn keep(&mut self, key: &[u8], value: &[u8]) -> bool {
        let last = (self.pages.last()).and_then(|page| Some(page.row(*page.slots.last()?).0));
        let fits = last.is_none_or(|last| last < key)
            && (1..=usize::from(u8::MAX)).contains(&key.len())
            && value.len() <= usize::from(MOST_ROW_BYTES);
        if fits {
            self.put(key, value);
        }
        fits
    }

    fn put(&mut self, key: &[u8], value: &[u8]) {
        let nth = self.page_of(key);
        let pages = Arc::make_mut(&mut self.pages);
        if pages.is_empty() {
            pages.push(Arc::default());
        }
        let page = Arc::make_mut(&mut pages[nth]);
        self.rows += u32::from(page.set(key, value));
        if page.used > PAGE_BYTES {
            let later = page.divide();
            pages.insert(nth + 1, Arc::new(later));
        }
    }

    /// Whether the row was there.
    fn remove(&mut self, key: &[u8]) -> Result<bool, TableError> {
        self.check_key(key)?;
        let nth = self.page_of(key);
        let Some(Ok(row)) = self.pages.get(nth).map(|page| page.find(key)) else {
            return Ok(false);
        };
        let pages = Arc::make_mut(&mut self.pages);
        let page = Arc::make_mut(&mut pages[nth]);
        page.remove(row);
        self.rows -= 1;
        let used = page.used;
        if page.slots.is_empty() {
            pages.remove(nth);
        } else if let Some(next) = pages.get(nth + 1)
            && used + next.used < JOINED_BYTES
        {
            let next = pages.remove(nth + 1);
            let page = Arc::make_mut(&mut pages[nth]);
            for (key, value) in next.rows(0) {
                let slot = page.put(key, value);
                page.slots.push(slot);
            }
        }
        Ok(true)
    }

    /// The hash of the rows. `hash` works out the hash of some bytes. Each page is hashed once
    /// after it changed.
    pub fn digest(&self, hash: impl Fn(&[u8]) -> [u8; 32]) -> [u8; 32] {
        let mut all = Vec::with_capacity(self.pages.len() * 32);
        for page in self.pages.iter() {
            let digest = page.digest.get_or_init(|| {
                let mut out = Vec::with_capacity(page.used + 4 * page.slots.len() + 4);
                page.encode(&mut out);
                hash(&out)
            });
            all.extend_from_slice(digest);
        }
        hash(&all)
    }

    /// The rows for a save, page by page.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.pages.len() as u32).to_le_bytes());
        for page in self.pages.iter() {
            page.encode(out);
        }
    }

    /// Reads what `encode` wrote. `None` when the bytes are not a table.
    pub fn decode(mod_id: &str, name: &str, bytes: &[u8]) -> Option<Self> {
        let mut bytes = bytes;
        let mut take = |count: usize| -> Option<&[u8]> {
            let (head, rest) = bytes.split_at_checked(count)?;
            bytes = rest;
            Some(head)
        };
        let mut table = Self::new(mod_id, name);
        let mut last: Option<Vec<u8>> = None;
        let mut pages = Vec::new();
        let count = u32::from_le_bytes(take(4)?.try_into().ok()?);
        for _ in 0..count {
            let rows = u32::from_le_bytes(take(4)?.try_into().ok()?);
            let mut page = Page::default();
            for _ in 0..rows {
                let key = usize::from(u16::from_le_bytes(take(2)?.try_into().ok()?));
                let value = usize::from(u16::from_le_bytes(take(2)?.try_into().ok()?));
                let (key, value) = take(key + value)?.split_at(key);
                if last.as_deref().is_some_and(|last| last >= key) {
                    return None;
                }
                last = Some(key.to_vec());
                let slot = page.put(key, value);
                page.slots.push(slot);
            }
            if page.slots.is_empty() || page.used > PAGE_BYTES {
                return None;
            }
            table.rows += rows;
            pages.push(Arc::new(page));
        }
        table.pages = Arc::new(pages);
        bytes.is_empty().then_some(table)
    }

    /// The keys whose rows differ from those of `before`, with the row that is there now.
    pub fn changes<'a>(&'a self, before: &'a Table) -> Vec<(&'a [u8], Option<&'a [u8]>)> {
        let shared = |page: &&Arc<Page>, others: &Table| {
            let nth = others.page_of(page.row(page.slots[0]).0);
            !(others.pages.get(nth)).is_some_and(|other| Arc::ptr_eq(page, other))
        };
        let now = self.pages.iter().filter(|page| shared(page, before));
        let then = before.pages.iter().filter(|page| shared(page, self));
        let mut changes = Vec::new();
        for (key, value) in now.flat_map(|page| page.rows(0)) {
            if before.get(key) != Some(value) {
                changes.push((key, Some(value)));
            }
        }
        for (key, _) in then.flat_map(|page| page.rows(0)) {
            if self.get(key).is_none() {
                changes.push((key, None));
            }
        }
        changes
    }
}

/// All tables of a campaign, sorted by their mod and their name.
#[derive(Debug, Clone, Default)]
pub struct Tables(Arc<Vec<Table>>);

impl PartialEq for Tables {
    /// A table without rows is as good as none.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.filled().eq(other.filled())
    }
}

impl Eq for Tables {}

impl Tables {
    /// The tables that `specs` declare with the rows that `kept` has. A table whose mod is not
    /// in the profile stays as it is, and nobody can change it. Every row of `kept` stays, also
    /// one that does not have the declared form. `fit` takes those out.
    pub fn declared(kept: &Tables, specs: &[TableSpec]) -> Tables {
        let mut tables: Vec<Table> = kept.filled().cloned().collect();
        for table in &mut tables {
            table.spec = None;
        }
        for spec in specs {
            let is_it = |table: &Table| *table.mod_id == *spec.mod_id && *table.name == *spec.name;
            let nth = tables.iter().position(is_it).unwrap_or_else(|| {
                tables.push(Table::new(&spec.mod_id, &spec.name));
                tables.len() - 1
            });
            tables[nth].spec = Some(spec.clone());
        }
        tables.sort_by(|a, b| (&a.mod_id, &a.name).cmp(&(&b.mod_id, &b.name)));
        Tables(Arc::new(tables))
    }

    /// Takes out the rows that do not have the form that their mod declares now. That happens
    /// after an update of a mod that changed a table without `on_save_upgrade`. Returns the
    /// mod, the table and how many rows were lost.
    pub fn fit(&mut self) -> Vec<(String, String, u32)> {
        let mut lost = Vec::new();
        for nth in 0..self.0.len() {
            let table = &self.0[nth];
            if table.spec.is_none() || table.all_fit() {
                continue;
            }
            let mut fitting = Table {
                pages: Arc::default(),
                rows: 0,
                ..table.clone()
            };
            for (key, value) in table.from(&[]) {
                let _ = fitting.set(key, value);
            }
            lost.push((
                table.mod_id.to_string(),
                table.name.to_string(),
                table.rows - fitting.rows,
            ));
            self.restore(nth, fitting);
        }
        lost
    }

    /// The tables that have rows.
    pub fn filled(&self) -> impl Iterator<Item = &Table> {
        self.0.iter().filter(|table| !table.is_empty())
    }

    /// Whether there is nothing to keep.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Table::is_empty)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Table> {
        self.0.iter()
    }

    /// The place of the mod's table with this number.
    pub fn find(&self, mod_id: &str, number: u32) -> Option<usize> {
        (self.0.iter()).position(|table| {
            table.number == number && *table.mod_id == *mod_id && table.spec.is_some()
        })
    }

    pub fn table(&self, nth: usize) -> Option<&Table> {
        self.0.get(nth)
    }

    /// The mod's table with this name.
    pub fn named(&self, mod_id: &str, name: &str) -> Option<&Table> {
        (self.0.iter()).find(|table| *table.mod_id == *mod_id && *table.name == *name)
    }

    /// Writes a row of the table number `nth`.
    pub fn set(&mut self, nth: usize, key: &[u8], value: &[u8]) -> Result<(), TableError> {
        let table = Arc::make_mut(&mut self.0).get_mut(nth);
        table.ok_or(TableError::Unknown)?.set(key, value)
    }

    /// Removes a row of the table number `nth`. Whether it was there.
    pub fn remove(&mut self, nth: usize, key: &[u8]) -> Result<bool, TableError> {
        let table = Arc::make_mut(&mut self.0).get_mut(nth);
        table.ok_or(TableError::Unknown)?.remove(key)
    }

    /// Puts the table number `nth` back as it was.
    pub fn restore(&mut self, nth: usize, table: Table) {
        if let Some(place) = Arc::make_mut(&mut self.0).get_mut(nth) {
            *place = table;
        }
    }

    /// Adds a table that a save kept. They must come in their order.
    pub fn push_kept(&mut self, table: Table) -> bool {
        let is_next = |last: &Table| (&last.mod_id, &last.name) < (&table.mod_id, &table.name);
        let fits = self.0.last().is_none_or(is_next);
        if fits {
            Arc::make_mut(&mut self.0).push(table);
        }
        fits
    }

    /// The rows that differ between `before` and `now`, each with the place of its table and its
    /// key.
    pub fn changed_rows(before: &Tables, now: &Tables) -> Vec<(usize, Vec<u8>)> {
        let mut rows = Vec::new();
        for (nth, table) in now.iter().enumerate() {
            let Some(old) = before.table(nth).filter(|old| *old != table) else {
                continue;
            };
            rows.extend(
                table
                    .changes(old)
                    .into_iter()
                    .map(|(key, _)| (nth, key.to_vec())),
            );
        }
        rows
    }

    /// Applies what `now` changed since `before`. Two cells of a universe that wrote different
    /// rows in one tick both keep them, and the later one wins for the same row.
    pub fn merge(&mut self, before: &Tables, now: &Tables) {
        for table in now.iter() {
            let is_it = |other: &Table| other.mod_id == table.mod_id && other.name == table.name;
            let (Some(old), Some(nth)) = (
                before.iter().find(|of| is_it(of)),
                self.0.iter().position(is_it),
            ) else {
                continue;
            };
            if old == table {
                continue;
            }
            for (key, value) in table.changes(old) {
                let _ = match value {
                    Some(value) => self.set(nth, key, value),
                    None => self.remove(nth, key).map(|_| ()),
                };
            }
        }
    }
}
