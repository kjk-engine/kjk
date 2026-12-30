//! The tables of the screens of mods (`kjk.view_tables@1`): the rows that this player's game
//! has now. A table can be much longer. A screen asks for the rows that it shows
//! (`screens::mod_screen`).

use std::collections::BTreeMap;
use std::sync::Arc;

/// The most rows of one table that are kept, and the most that a view module fills. The rows that
/// are farthest from the last ones that came go first.
pub const MOST_KEPT_ROWS: usize = 4_096;

/// Every table, by its mod and its name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables(BTreeMap<(String, String), Arc<Table>>);

/// A table, with the rows of it that are at hand.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    /// How many rows the whole table has.
    pub total: usize,
    /// A view module of the mod fills the table on this computer. The screen then asks nobody
    /// for its rows.
    pub own: bool,
    rows: BTreeMap<usize, Kept>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Kept {
    row: TableRow,
    /// The table has changed since the row came. It shows until a new one comes.
    stale: bool,
}

/// A row of a table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableRow {
    /// The number that the mod gave the row.
    pub key: i64,
    pub cells: Vec<TableCell>,
}

/// What a cell of a table shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum TableCell {
    #[default]
    Empty,
    Text(String),
    Number(i64),
    /// It shows with two decimals at the most.
    Decimal(f32),
    /// The name of a texture.
    Icon(String),
    /// A line of the game's talk table.
    Line(u32),
}

impl TableCell {
    /// The cell as a list draws it.
    pub fn field(&self) -> crate::paint::Field {
        let text = match self {
            Self::Empty | Self::Icon(_) | Self::Line(_) => String::new(),
            Self::Text(text) => text.clone(),
            Self::Number(number) => number.to_string(),
            Self::Decimal(number) => {
                let long = format!("{number:.2}");
                long.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        };
        crate::paint::Field {
            text: crate::strings::bytes(&text),
            told: match self {
                Self::Line(line) => Some(*line),
                _ => None,
            },
            icon: match self {
                Self::Icon(name) => Some(name.clone()),
                _ => None,
            },
        }
    }
}

impl Table {
    /// Row `index`, if it is at hand.
    pub fn row(&self, index: usize) -> Option<&TableRow> {
        self.rows.get(&index).map(|kept| &kept.row)
    }

    /// Whether row `index` has to be asked for: it is not at hand, or it is an old one.
    pub fn wants(&self, index: usize) -> bool {
        !self.own && index < self.total && self.rows.get(&index).is_none_or(|kept| kept.stale)
    }

    /// The row `index` for a view module to write in. The row has to be in the table, and only
    /// the first 4,096 rows can have cells.
    pub fn own_row(&mut self, index: usize) -> Option<&mut TableRow> {
        let is_there = index < self.total.min(MOST_KEPT_ROWS);
        is_there.then(|| &mut self.rows.entry(index).or_default().row)
    }

    /// Gives the table `total` rows. The rows past the end go.
    pub fn resize(&mut self, total: usize) {
        self.total = total;
        self.rows.split_off(&total);
    }

    /// Takes the rows of a page, which begins with row `first`. The whole table has `total`
    /// rows. A page without rows says that the table has changed, so every row is old then.
    pub fn take(&mut self, first: usize, total: usize, rows: Vec<TableRow>) {
        self.resize(total);
        if rows.is_empty() {
            for kept in self.rows.values_mut() {
                kept.stale = true;
            }
        }
        let fresh = rows.into_iter().map(|row| Kept { row, stale: false });
        let numbered = (first..total).zip(fresh);
        self.rows.extend(numbered);
        while self.rows.len() > MOST_KEPT_ROWS {
            let ends = (self.rows.keys().next(), self.rows.keys().next_back());
            let (Some(low), Some(high)) = ends else {
                return;
            };
            if first.abs_diff(*low) > first.abs_diff(*high) {
                self.rows.pop_first();
            } else {
                self.rows.pop_last();
            }
        }
    }
}

impl Tables {
    /// The table `name` of the mod `owner`, once somebody filled it.
    pub fn get(&self, owner: &str, name: &str) -> Option<&Table> {
        let key = (owner.to_string(), name.to_string());
        self.0.get(&key).map(|table| &**table)
    }

    /// The same table to write in. It is made when it is not there.
    pub fn of(&mut self, owner: &str, name: &str) -> &mut Table {
        let key = (owner.to_string(), name.to_string());
        Arc::make_mut(self.0.entry(key).or_default())
    }

    /// How many tables the mod `owner` has.
    pub fn count_of(&self, owner: &str) -> usize {
        self.0.keys().filter(|(of, _)| of == owner).count()
    }

    /// Every table with its mod and its name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str, &Table)> {
        let all = self.0.iter();
        all.map(|((owner, name), table)| (owner.as_str(), name.as_str(), &**table))
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Drops the tables that came from the host, once no screen shows them. The next screen
    /// begins with the numbers of its own time.
    pub fn drop_sent(&mut self) {
        self.0.retain(|_, table| table.own);
    }
}
