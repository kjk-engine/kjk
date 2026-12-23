//! Changes in a TOML file that somebody else wrote.
//!
//! Studio writes its files as plain TOML. A mod that was not made in Studio
//! has files with comments, with their own order and with fields that Studio
//! does not read. `merged` puts into such a file only what changed: it takes
//! the file as Studio wrote it before the change and after it, and carries
//! the difference over.

use std::collections::BTreeMap;

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

/// The fields that name a row of a list, such as a prop, a light kind, a quest,
/// an entry of a quest and a level of a project.
const NAMES: [&[&str]; 5] = [
    &["name"],
    &["texture", "on"],
    &["Tag"],
    &["ID"],
    &["module", "area"],
];

/// The file `disk` with the differences between `old` and `new` in it. `old`
/// is what Studio writes for the content of `disk`, and `new` is what it
/// writes for the changed content.
///
/// With `record`, `old` and `new` are files with that one record, and the
/// changes go to that record of `disk`, which can have more records.
///
/// The error says what the changed file could not keep.
pub fn merged(disk: &str, old: &str, new: &str, record: Option<&str>) -> Result<String, String> {
    if old == new {
        return Ok(disk.to_string());
    }
    let read = |text: &str| -> Result<DocumentMut, String> {
        text.trim_start_matches('\u{feff}')
            .parse()
            .map_err(|error| format!("The file is not valid TOML: {error}"))
    };
    let (mut document, old, new) = (read(disk)?, read(old)?, read(new)?);
    let mut merge = Merge::default();
    let place = match record {
        Some(record) => record_mut(document.as_table_mut(), record)?,
        None => document.as_table_mut(),
    };
    merge.table(place, old.as_table(), new.as_table())?;
    if !merge.after.is_empty() {
        let trailing = document.trailing().as_str().unwrap_or("");
        document.set_trailing(format!("{}{trailing}", merge.after));
    }

    let mut text = document.to_string();
    let mut had = counted(comments(disk));
    for kept in comments(&text).into_iter().chain(merge.gone) {
        if let Some(count) = had.get_mut(&kept) {
            *count -= 1;
        }
    }
    if let Some((lost, _)) = had.iter().find(|(_, count)| **count > 0) {
        return Err(format!("The change has no place for the comment {lost:?}"));
    }
    if disk.contains("\r\n") {
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if disk.starts_with('\u{feff}') {
        text.insert(0, '\u{feff}');
    }
    Ok(text)
}

/// The table of the record `record` in a file of records. A file that has no
/// such record gets one.
fn record_mut<'a>(root: &'a mut Table, record: &str) -> Result<&'a mut Table, String> {
    let is = |table: &Table| {
        let name = table.get("record").and_then(Item::as_str);
        name.is_some_and(|name| name.trim().eq_ignore_ascii_case(record))
    };
    if is(root) {
        return Ok(root);
    }
    if root.contains_key("record") {
        return Err(format!(
            "The file has room for only one record, which is not {record}"
        ));
    }
    let list = root
        .entry("records")
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .ok_or("The file does not write its records as [[records]]")?;
    let found = list.iter().position(is);
    let at = found.unwrap_or(list.len());
    if found.is_none() {
        let mut table = Table::new();
        table.insert("record", toml_edit::value(record));
        list.push(table);
    }
    Ok(list.get_mut(at).expect("the row was found or added"))
}

#[derive(Default)]
struct Merge {
    /// The comments that went with a field or a row that the change removed.
    gone: Vec<String>,
    /// The comments before removed rows that have no row after them.
    after: String,
}

impl Merge {
    fn table(
        &mut self,
        disk: &mut dyn TableLike,
        old: &dyn TableLike,
        new: &dyn TableLike,
    ) -> Result<(), String> {
        let mut keys: Vec<&str> = old.iter().map(|(key, _)| key).collect();
        keys.extend(
            new.iter()
                .map(|(key, _)| key)
                .filter(|key| !old.contains_key(key)),
        );
        for key in keys {
            match (old.get(key), new.get(key)) {
                (Some(before), Some(after)) if text(before) == text(after) => {}
                (Some(before), Some(after)) => match disk.get_mut(key) {
                    Some(kept) => self
                        .item(kept, before, after)
                        .map_err(|why| format!("{key}: {why}"))?,
                    None => _ = disk.insert(key, unplaced(after)),
                },
                (_, Some(after)) => _ = disk.insert(key, unplaced(after)),
                (before, None) => {
                    // The comments before the rows of a list stay in the file.
                    let named = |why: String| format!("{key}: {why}");
                    match (disk.get_mut(key), before.and_then(rows)) {
                        (Some(Item::ArrayOfTables(kept)), Some(old)) => {
                            self.tables(kept, &old, &[]).map_err(named)?;
                        }
                        (Some(Item::Value(Value::Array(kept))), Some(old)) => {
                            self.list(kept, &old, &[]).map_err(named)?;
                            let inside = kept.trailing().as_str().unwrap_or("");
                            if !comments(inside).is_empty() {
                                continue;
                            }
                        }
                        _ => {}
                    }
                    let before = (disk.key(key))
                        .and_then(|key| key.leaf_decor().prefix()?.as_str())
                        .map_or_else(Vec::new, comments);
                    self.gone.extend(before);
                    if let Some(removed) = disk.remove(key) {
                        self.gone.extend(comments(&alone(removed)));
                    }
                }
            }
        }
        Ok(())
    }

    fn item(&mut self, kept: &mut Item, before: &Item, after: &Item) -> Result<(), String> {
        const OTHER: &str = "The file writes this value in a way that kjk Studio cannot change";
        // A file can have one value in the place of a small table, such as the
        // key of a text. Then the whole table takes the place of the value.
        if let (Some(old), Some(new)) = (before.as_table_like(), after.as_table_like())
            && let Some(kept) = kept.as_table_like_mut()
        {
            return self.table(kept, old, new);
        }
        if let (Some(old), Some(new)) = (rows(before), rows(after)) {
            return match kept {
                Item::ArrayOfTables(kept) => self.tables(kept, &old, &new),
                Item::Value(Value::Array(kept)) => self.list(kept, &old, &new),
                _ => Err(OTHER.into()),
            };
        }
        match (kept, before, after) {
            (Item::Value(kept), Item::Value(before), Item::Value(after)) => {
                value(kept, before, after);
                Ok(())
            }
            _ => Err(OTHER.into()),
        }
    }

    /// Changes the `[[…]]` tables `kept`.
    fn tables(
        &mut self,
        kept: &mut ArrayOfTables,
        old: &[&dyn TableLike],
        new: &[&dyn TableLike],
    ) -> Result<(), String> {
        let had: Vec<Table> = std::mem::take(kept).into_iter().collect();
        let pairs = pairs(old, new);
        let in_place = pairs.iter().flatten().is_sorted()
            && pairs
                .iter()
                .skip_while(|pair| pair.is_some())
                .all(Option::is_none);
        let (made, after) = self.rows(had, &pairs, old, new, |table| table, new_table)?;
        self.after.push_str(&after);
        for mut table in made {
            if !in_place {
                table.set_position(None);
            }
            kept.push(table);
        }
        Ok(())
    }

    /// Changes the inline tables of the array `kept`.
    fn list(
        &mut self,
        kept: &mut Array,
        old: &[&dyn TableLike],
        new: &[&dyn TableLike],
    ) -> Result<(), String> {
        const NOT: &str = "The file has an entry in this list that kjk Studio cannot change";
        let had: Option<Vec<InlineTable>> = (kept.iter())
            .map(|value| value.as_inline_table().cloned())
            .collect();
        let had = had.ok_or(NOT)?;
        // A new row stands on a line of its own when the other rows do.
        let space = |table: &InlineTable| {
            let before = table.decor().prefix()?.as_str()?;
            Some(before[before.rfind('\n')?..].to_string())
        };
        let line = had.first().and_then(space);
        let (made, after) = self.rows(
            had,
            &pairs(old, new),
            old,
            new,
            |table| table as &mut dyn TableLike,
            |row| {
                let mut made = new_inline(row);
                if let Some(line) = &line {
                    made.decor_mut().set_prefix(line.clone());
                }
                made
            },
        )?;
        kept.clear();
        for table in made {
            kept.push_formatted(Value::InlineTable(table));
        }
        if !after.is_empty() {
            let trailing = kept.trailing().as_str().unwrap_or("");
            // The closing bracket keeps its own line.
            let after = match trailing.trim_start_matches([' ', '\t']).starts_with('\n') {
                true => after.trim_end(),
                false => &after,
            };
            kept.set_trailing(format!("{after}{trailing}"));
        }
        Ok(())
    }

    /// The rows `had`, which `old` describes, as `new` has them. A comment
    /// before a removed row goes to the row after it. Returns the comments that
    /// have no row after them too.
    fn rows<T: Row>(
        &mut self,
        had: Vec<T>,
        pairs: &[Option<usize>],
        old: &[&dyn TableLike],
        new: &[&dyn TableLike],
        like: impl Fn(&mut T) -> &mut dyn TableLike,
        make: impl Fn(&dyn TableLike) -> T,
    ) -> Result<(Vec<T>, String), String> {
        if had.len() != old.len() {
            return Err("The file has a row that kjk Studio does not read".into());
        }
        let mut had: Vec<Option<T>> = had.into_iter().map(Some).collect();
        let mut waiting = String::new();
        for (at, row) in had.iter_mut().enumerate() {
            if pairs.contains(&Some(at)) {
                if let Some(row) = row
                    && !waiting.is_empty()
                {
                    row.put_before(&std::mem::take(&mut waiting));
                }
            } else if let Some(removed) = row.take() {
                let before = removed.before();
                if !comments(&before).is_empty() {
                    waiting.push_str(&before);
                }
                self.gone.extend(comments(&removed.shown()));
            }
        }
        let made: Result<Vec<T>, String> = (pairs.iter().zip(new))
            .map(|(pair, new)| match pair {
                Some(at) => {
                    let mut row = had[*at].take().expect("a row has one place");
                    self.table(like(&mut row), old[*at], *new)?;
                    Ok(row)
                }
                None => Ok(make(*new)),
            })
            .collect();
        Ok((made?, waiting))
    }
}

/// A row of a list in a file.
trait Row: Clone + Into<Item> {
    /// What stands before the row, such as a comment.
    fn before(&self) -> String;
    fn put_before(&mut self, text: &str);
    /// The row's own text without what stands before it.
    fn shown(&self) -> String;
}

/// The text of a file that has only `item`.
fn alone(item: Item) -> String {
    let mut file = DocumentMut::new();
    file.insert("item", item);
    file.to_string()
}

macro_rules! row {
    ($kind:ty) => {
        impl Row for $kind {
            fn before(&self) -> String {
                let prefix = self.decor().prefix().and_then(|prefix| prefix.as_str());
                prefix.unwrap_or("").to_string()
            }

            fn put_before(&mut self, text: &str) {
                let before = format!("{text}{}", self.before());
                self.decor_mut().set_prefix(before);
            }

            fn shown(&self) -> String {
                let mut bare = self.clone();
                bare.decor_mut().clear();
                alone(bare.into())
            }
        }
    };
}
row!(Table);
row!(InlineTable);

/// For each row of `new` the row of `old` that it was before the change.
fn pairs(old: &[&dyn TableLike], new: &[&dyn TableLike]) -> Vec<Option<usize>> {
    type Same = fn((usize, &dyn TableLike), (usize, &dyn TableLike)) -> bool;
    let rules: [Same; 5] = [
        |(_, old), (_, new)| name(old).is_some() && name(old) == name(new),
        |(_, old), (_, new)| row_text(old, &[]) == row_text(new, &[]),
        |(_, old), (_, new)| name(old).is_none() && name(new).is_none(),
        // A row with a new name.
        |(_, old), (_, new)| match (names(old), names(new)) {
            (Some(keys), Some(same)) => keys == same && row_text(old, keys) == row_text(new, keys),
            _ => false,
        },
        // A quest or an entry with a new name and with other changes. Studio
        // adds a new one at the end, so it does not take the place of another.
        |(was, old), (at, new)| {
            let keys = names(old);
            was == at && keys == names(new) && matches!(keys, Some(["Tag"] | ["ID"]))
        },
    ];
    let mut pairs = vec![None; new.len()];
    for same in rules {
        for at in 0..new.len() {
            if pairs[at].is_none() {
                pairs[at] = (0..old.len()).find(|was| {
                    !pairs.contains(&Some(*was)) && same((*was, old[*was]), (at, new[at]))
                });
            }
        }
    }
    pairs
}

/// The fields that name `row`.
fn names(row: &dyn TableLike) -> Option<&'static [&'static str]> {
    (NAMES.into_iter()).find(|keys| keys.iter().all(|key| row.contains_key(key)))
}

fn name(row: &dyn TableLike) -> Option<String> {
    let parts: Vec<String> = (names(row)?.iter().filter_map(|key| row.get(key)))
        .map(text)
        .collect();
    Some(parts.join(" "))
}

/// `item` as text, with everything in it. A `[table]` on its own prints only
/// its values, without the tables in it.
fn text(item: &Item) -> String {
    let whole = item.clone().into_value();
    whole.map_or_else(
        |_| String::new(),
        |value| value.to_string().trim().to_string(),
    )
}

/// The fields of `row` besides those of `without`.
fn row_text(row: &dyn TableLike, without: &[&str]) -> String {
    (row.iter())
        .filter(|(key, _)| !without.contains(key))
        .map(|(key, item)| format!("{key} = {}\n", text(item)))
        .collect()
}

/// The rows of a list of tables, which is empty, `[[…]]` or `[{…}, {…}]`.
fn rows(item: &Item) -> Option<Vec<&dyn TableLike>> {
    match item {
        Item::ArrayOfTables(tables) => {
            Some(tables.iter().map(|table| table as &dyn TableLike).collect())
        }
        Item::Value(Value::Array(list)) => (list.iter())
            .map(|value| value.as_inline_table().map(|table| table as &dyn TableLike))
            .collect(),
        _ => None,
    }
}

/// Changes `kept` where `before` and `after` differ. The spaces and the
/// comments around it stay.
fn value(kept: &mut Value, before: &Value, after: &Value) {
    let bare = |value: &Value| value.to_string().trim().to_string();
    if bare(before) == bare(after) {
        return;
    }
    if let (Value::Array(kept), Value::Array(before), Value::Array(after)) =
        (&mut *kept, before, after)
        && kept.len() == before.len()
        && kept.len() == after.len()
    {
        for ((kept, before), after) in kept.iter_mut().zip(before).zip(after) {
            value(kept, before, after);
        }
        return;
    }
    let around = kept.decor().clone();
    *kept = after.clone();
    *kept.decor_mut() = around;
}

/// A copy of `item` for another file. The place that its tables have in their
/// own file means nothing there.
fn unplaced(item: &Item) -> Item {
    match item {
        Item::Table(table) => Item::Table(new_table(table)),
        Item::ArrayOfTables(tables) => {
            Item::ArrayOfTables(tables.iter().map(|table| new_table(table)).collect())
        }
        other => other.clone(),
    }
}

fn new_table(row: &dyn TableLike) -> Table {
    let mut table = Table::new();
    for (key, item) in row.iter() {
        table.insert(key, unplaced(item));
    }
    table.decor_mut().set_prefix("\n");
    table
}

fn new_inline(row: &dyn TableLike) -> InlineTable {
    let mut table = InlineTable::new();
    for (key, item) in row.iter() {
        if let Ok(value) = item.clone().into_value() {
            table.insert(key, value);
        }
    }
    table
}

fn counted(texts: Vec<String>) -> BTreeMap<String, i64> {
    let mut counts = BTreeMap::new();
    for text in texts {
        *counts.entry(text).or_insert(0) += 1;
    }
    counts
}

/// Every comment of the TOML text `text`, in order.
pub fn comments(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['#', '"', '\'']) {
        rest = &rest[at..];
        rest = if rest.starts_with('#') {
            let end = rest.find('\n').unwrap_or(rest.len());
            found.push(rest[..end].trim_end().to_string());
            &rest[end..]
        } else {
            after_string(rest)
        };
    }
    found
}

/// What follows the string that `text` starts with.
fn after_string(text: &str) -> &str {
    let quote = ["\"\"\"", "'''", "\"", "'"]
        .into_iter()
        .find(|quote| text.starts_with(quote))
        .expect("the text starts with a quote");
    let mut rest = &text[quote.len()..];
    while !rest.is_empty() && !rest.starts_with(quote) {
        let escaped = rest.starts_with('\\') && quote.starts_with('"');
        let mut letters = rest.chars();
        letters.next();
        if escaped {
            letters.next();
        }
        rest = letters.as_str();
    }
    let after = rest.strip_prefix(quote).unwrap_or("");
    // A string between three quotes can end with one or two quotes of its own.
    let own = match quote.len() {
        3 => after.len() - after.trim_start_matches(&quote[..1]).len(),
        _ => 0,
    };
    &after[own.min(2)..]
}
