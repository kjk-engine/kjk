//! The functions of `kjk.view_tables@1` that a view module can import
//! (`mod_abi::screens::view_screens`). Those of a module on the host are in `crate::screens`.

use std::collections::BTreeMap;

use mod_abi::screens::{
    IMPORT_BUS_SET_CELL_ICON, IMPORT_BUS_SET_CELL_NUM, IMPORT_BUS_SET_CELL_TEXT,
    IMPORT_BUS_SET_ROW_KEY, IMPORT_BUS_SET_TABLE_LEN, IMPORT_CLOSE_SCREEN, IMPORT_OPEN_SCREEN,
    IMPORT_READ_OPEN_SCREEN, IMPORT_READ_TABLE, MOST_CELL_BYTES, MOST_CELLS, MOST_ICON_BYTES,
    MOST_NAME_BYTES, MOST_SCREEN_NAME_BYTES, MOST_TABLE_WRITES, MOST_VIEW_TABLE_ROWS,
    SCREENS_MODULE, TableState, VIEW_INVALID, is_name, screen_parts,
};
use mod_abi::view::{FUEL_BATCH_BASE, FUEL_SINGLE_OP};
use wasmparser::ValType::{self, F32, I32, I64};
use wasmtime::{Caller, Linker};

use super::{ViewStoreData, debit_fuel, read_guest_str, write_guest_bytes};

type C<'a> = Caller<'a, ViewStoreData>;

/// What a player's game shows of the screens of mods in one frame. The game makes it only when a
/// view module uses `kjk.view_tables@1`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewScreens {
    /// The mod and the name of the screen that is open, such as `my-mod:market`.
    pub open: Option<String>,
    /// The tables that the game knows, by their mod and their name.
    pub tables: BTreeMap<(String, String), TableState>,
}

/// What a view module does with the screens of its mod. The game carries the list out in its
/// order.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewScreenCommand {
    /// Opens a screen, which is given with the mod that has it.
    Open(String),
    /// Closes the screen of the mod that is open.
    Close,
    /// Changes a table of the mod.
    Table { table: String, write: TableWrite },
}

/// A change of a table.
#[derive(Debug, Clone, PartialEq)]
pub enum TableWrite {
    /// How many rows the table has.
    Len(u32),
    Key {
        row: u32,
        key: i64,
    },
    Cell {
        row: u32,
        column: u32,
        cell: ViewCell,
    },
}

/// What a view module puts in a cell.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewCell {
    Text(String),
    Number(f32),
    Icon(String),
}

/// The functions with their parameters. Each of them answers with an `i32`.
pub(super) const IMPORTS: [(&str, &[ValType]); 9] = [
    (IMPORT_OPEN_SCREEN, &[I32; 2]),
    (IMPORT_CLOSE_SCREEN, &[]),
    (IMPORT_READ_OPEN_SCREEN, &[I32; 2]),
    (IMPORT_BUS_SET_TABLE_LEN, &[I32; 3]),
    (IMPORT_BUS_SET_ROW_KEY, &[I32, I32, I32, I64]),
    (IMPORT_BUS_SET_CELL_TEXT, &[I32; 6]),
    (IMPORT_BUS_SET_CELL_ICON, &[I32; 6]),
    (IMPORT_BUS_SET_CELL_NUM, &[I32, I32, I32, I32, F32]),
    (IMPORT_READ_TABLE, &[I32; 3]),
];

fn commands<'a>(caller: &'a mut C<'_>) -> &'a mut Vec<ViewScreenCommand> {
    &mut caller.data_mut().output.screens
}

/// The name of a table that is right.
fn table_name(caller: &mut C<'_>, (ptr, len): (i32, i32)) -> Option<String> {
    read_guest_str(caller, ptr, len, MOST_NAME_BYTES).filter(|name| is_name(name))
}

/// Notes a change of the table whose name is at `name`. A frame has room for
/// `MOST_TABLE_WRITES` of them.
fn write(
    caller: &mut C<'_>,
    name: (i32, i32),
    change: impl FnOnce(&mut C<'_>) -> Option<TableWrite>,
) -> wasmtime::Result<i32> {
    debit_fuel(caller, FUEL_SINGLE_OP)?;
    let table = table_name(caller, name);
    let change = change(caller);
    let (Some(table), Some(write)) = (table, change) else {
        return Ok(VIEW_INVALID);
    };
    let is_table =
        |command: &&ViewScreenCommand| matches!(command, ViewScreenCommand::Table { .. });
    let commands = commands(caller);
    if commands.iter().filter(is_table).count() >= MOST_TABLE_WRITES {
        return Ok(VIEW_INVALID);
    }
    commands.push(ViewScreenCommand::Table { table, write });
    Ok(0)
}

/// The number of a row that a table of a view module can have.
fn row_of(row: i32) -> Option<u32> {
    let row = u32::try_from(row).ok();
    row.filter(|row| *row < MOST_VIEW_TABLE_ROWS)
}

fn cell(row: i32, column: i32, cell: Option<ViewCell>) -> Option<TableWrite> {
    let column = u32::try_from(column).ok();
    Some(TableWrite::Cell {
        row: row_of(row)?,
        column: column.filter(|column| (*column as usize) < MOST_CELLS)?,
        cell: cell?,
    })
}

pub(super) fn register(linker: &mut Linker<ViewStoreData>) -> wasmtime::Result<()> {
    let module = SCREENS_MODULE;
    linker.func_wrap(
        module,
        IMPORT_OPEN_SCREEN,
        |mut caller: C<'_>, name: i32, len: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
            let Some(name) = read_guest_str(&mut caller, name, len, MOST_SCREEN_NAME_BYTES) else {
                return Ok(VIEW_INVALID);
            };
            let own = &caller.data().config.mod_id;
            let whole = match name.contains(':') {
                true => name,
                false => format!("{own}:{name}"),
            };
            if screen_parts(&whole).is_none_or(|(owner, _)| owner != own) {
                return Ok(VIEW_INVALID);
            }
            let commands = commands(&mut caller);
            commands.retain(|command| matches!(command, ViewScreenCommand::Table { .. }));
            commands.push(ViewScreenCommand::Open(whole));
            Ok(0)
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_CLOSE_SCREEN,
        |mut caller: C<'_>| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let commands = commands(&mut caller);
            commands.retain(|command| matches!(command, ViewScreenCommand::Table { .. }));
            commands.push(ViewScreenCommand::Close);
            Ok(0)
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_READ_OPEN_SCREEN,
        |mut caller: C<'_>, out: i32, cap: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
            let data = caller.data();
            let screens = data.input.as_ref().and_then(|input| input.screens.as_ref());
            let open = screens.and_then(|screens| screens.open.as_deref());
            let own = open.and_then(screen_parts);
            let own = own.filter(|(owner, _)| *owner == data.config.mod_id);
            let name = own.map_or("", |(_, name)| name).to_string();
            let has_room = usize::try_from(cap).is_ok_and(|cap| cap >= name.len());
            let is_done = has_room && write_guest_bytes(&mut caller, out, name.as_bytes());
            Ok(if is_done {
                name.len() as i32
            } else {
                VIEW_INVALID
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_BUS_SET_TABLE_LEN,
        |mut caller: C<'_>, table: i32, len: i32, rows: i32| {
            write(&mut caller, (table, len), |_| {
                let rows = u32::try_from(rows).ok();
                rows.filter(|rows| *rows <= MOST_VIEW_TABLE_ROWS)
                    .map(TableWrite::Len)
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_BUS_SET_ROW_KEY,
        |mut caller: C<'_>, table: i32, len: i32, row: i32, key: i64| {
            write(&mut caller, (table, len), |_| {
                let row = row_of(row)?;
                Some(TableWrite::Key { row, key })
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_BUS_SET_CELL_TEXT,
        |mut caller: C<'_>, table: i32, len: i32, row: i32, column: i32, text: i32, size: i32| {
            write(&mut caller, (table, len), |caller| {
                let text = read_guest_str(caller, text, size, MOST_CELL_BYTES);
                cell(row, column, text.map(ViewCell::Text))
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_BUS_SET_CELL_ICON,
        |mut caller: C<'_>, table: i32, len: i32, row: i32, column: i32, name: i32, size: i32| {
            write(&mut caller, (table, len), |caller| {
                let name = read_guest_str(caller, name, size, MOST_ICON_BYTES);
                let name = name.filter(|name| super::is_resref(name));
                cell(row, column, name.map(ViewCell::Icon))
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_BUS_SET_CELL_NUM,
        |mut caller: C<'_>, table: i32, len: i32, row: i32, column: i32, number: f32| {
            write(&mut caller, (table, len), |_| {
                let number = number.is_finite().then_some(ViewCell::Number(number));
                cell(row, column, number)
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_READ_TABLE,
        |mut caller: C<'_>, table: i32, len: i32, out: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
            let Some(name) = table_name(&mut caller, (table, len)) else {
                return Ok(VIEW_INVALID);
            };
            let data = caller.data();
            let screens = data.input.as_ref().and_then(|input| input.screens.as_ref());
            let key = (data.config.mod_id.clone(), name);
            let Some(state) = screens.and_then(|screens| screens.tables.get(&key).copied()) else {
                return Ok(0);
            };
            let is_done = write_guest_bytes(&mut caller, out, &state.to_bytes());
            Ok(if is_done { 1 } else { VIEW_INVALID })
        },
    )?;
    Ok(())
}
