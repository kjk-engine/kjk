//! The 2DAs readers look rows up in, each read and parsed once by name (a
//! scene's creatures parse `appearance.2da` once between them). Cells are
//! read with `TwoDa`'s typed readers (`text`, `int`, `float`, `flag`,
//! `hex`, `resref`).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::twoda::TwoDa;

use crate::module::Source;

/// Why a 2DA table did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableError {
    /// The source returned no bytes for the table.
    Missing,
    /// The table's bytes did not parse as a binary 2DA (`TwoDa::parse`).
    Parse(String),
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TableError::Missing => f.write_str("not found"),
            TableError::Parse(why) => f.write_str(why),
        }
    }
}

/// 2DAs by lowercase name; `Err` for one that is missing or does not parse.
#[derive(Debug, Default, Clone)]
pub struct Tables(BTreeMap<String, Result<Arc<TwoDa>, TableError>>);

impl Tables {
    /// `name`.2da as `source` resolves it, read the first time.
    pub fn get(&mut self, source: &dyn Source, name: &str) -> Option<Arc<TwoDa>> {
        self.get_checked(source, name).ok()
    }

    /// `name`.2da as `source` resolves it, distinguishing a missing table from
    /// one whose bytes did not parse.
    pub fn get_checked(
        &mut self,
        source: &dyn Source,
        name: &str,
    ) -> Result<Arc<TwoDa>, TableError> {
        self.get_checked_with(name, |name| source.read(name, ResType::TWO_DA))
    }

    /// `name`.2da, read by `read` the first time.
    pub fn get_with(
        &mut self,
        name: &str,
        read: impl FnOnce(&str) -> Option<Vec<u8>>,
    ) -> Option<Arc<TwoDa>> {
        self.get_checked_with(name, read).ok()
    }

    /// `name`.2da, read by `read` the first time, keeping the parse error if
    /// the bytes did not parse.
    pub fn get_checked_with(
        &mut self,
        name: &str,
        read: impl FnOnce(&str) -> Option<Vec<u8>>,
    ) -> Result<Arc<TwoDa>, TableError> {
        let name = name.to_ascii_lowercase();
        if let Some(known) = self.0.get(&name) {
            return known.clone();
        }
        let table = match read(&name) {
            None => Err(TableError::Missing),
            Some(bytes) => TwoDa::parse(&bytes)
                .map(Arc::new)
                .map_err(|error| TableError::Parse(error.to_string())),
        };
        self.0.insert(name, table.clone());
        table
    }

    /// Forgets every table (a module entered may override one).
    pub fn clear(&mut self) {
        self.0.clear();
    }
}
