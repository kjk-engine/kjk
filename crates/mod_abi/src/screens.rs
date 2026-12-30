//! The capability `kjk.view_tables@1`.
//!
//! With it a mod has screens of its own, such as a market or a list of factions. A screen is a
//! file `ui/screens/<name>.toml` of the mod (`docs/modding-sdk/screens.md`). A module or a script
//! on the host opens it for a player, fills its tables and hears what the player does on it. A
//! view module (`[view_wasm]`) can open the mod's screens too, and it can fill tables with what
//! it knows itself.
//!
//! A table can be much longer than what a player sees of it. The screen therefore asks the host
//! for the rows that it shows. The mod hears `screen.page.asked` and answers with
//! [`sim_screens::send_page`]. Only the player who asked gets the page, and nothing is sent while
//! the screen is closed.
//!
//! The functions of the host work in the functions that `crate::interop` names. The functions of
//! a view module work only in `kjk_view_frame`.

/// The capability that lets a mod have screens.
pub const SCREENS_CAPABILITY: &str = "kjk.view_tables@1";
/// The module that the functions of `kjk.view_tables@1` are imported from.
pub const SCREENS_MODULE: &str = "kjk_view_tables_v1";

/// `open_screen(who, name, name_len, about) -> 0`
///
/// A view module has it too, as `open_screen(name, name_len) -> 0`.
pub const IMPORT_OPEN_SCREEN: &str = "open_screen";
/// `close_screen(who) -> 0`
///
/// A view module has it too, as `close_screen() -> 0`.
pub const IMPORT_CLOSE_SCREEN: &str = "close_screen";
/// `set_screen_value(who, key, key_len, value, value_len) -> 0`
pub const IMPORT_SET_SCREEN_VALUE: &str = "set_screen_value";
/// `send_page(who, page, page_len) -> 0`
pub const IMPORT_SEND_PAGE: &str = "send_page";
/// `list_viewers(name, name_len, out, most) -> how many rows of two numbers it wrote`
pub const IMPORT_LIST_VIEWERS: &str = "list_viewers";

/// `read_open_screen(out, out_cap) -> length of the name, or 0 when no screen of the mod is open`
pub const IMPORT_READ_OPEN_SCREEN: &str = "read_open_screen";
/// `bus_set_table_len(table, table_len, rows) -> 0`
pub const IMPORT_BUS_SET_TABLE_LEN: &str = "bus_set_table_len";
/// `bus_set_row_key(table, table_len, row, key: i64) -> 0`
pub const IMPORT_BUS_SET_ROW_KEY: &str = "bus_set_row_key";
/// `bus_set_cell_text(table, table_len, row, column, text, text_len) -> 0`
pub const IMPORT_BUS_SET_CELL_TEXT: &str = "bus_set_cell_text";
/// `bus_set_cell_icon(table, table_len, row, column, name, name_len) -> 0`
pub const IMPORT_BUS_SET_CELL_ICON: &str = "bus_set_cell_icon";
/// `bus_set_cell_num(table, table_len, row, column, number: f32) -> 0`
pub const IMPORT_BUS_SET_CELL_NUM: &str = "bus_set_cell_num";
/// `read_table(table, table_len, out) -> 1, or 0 when nobody filled the table yet`
pub const IMPORT_READ_TABLE: &str = "read_table";

/// The most bytes of the name of a screen with the mod that has it, such as
/// `my-mod:market_terminal`.
pub const MOST_SCREEN_NAME_BYTES: usize = 128;
/// The most bytes of the name of a table, of a value and of a control.
pub const MOST_NAME_BYTES: usize = 48;
/// The most bytes of a page.
pub const MOST_PAGE_BYTES: usize = 8 * 1024;
/// The most rows of a page.
pub const MOST_PAGE_ROWS: usize = 64;
/// The most cells of a row.
pub const MOST_CELLS: usize = 12;
/// The most bytes of the text of a cell.
pub const MOST_CELL_BYTES: usize = 128;
/// The most bytes of the name of a picture in a cell.
pub const MOST_ICON_BYTES: usize = 16;
/// The most rows of a table.
pub const MOST_TABLE_ROWS: u32 = 100_000;
/// The most rows of a table that a view module fills. The game keeps every row of such a table, and
/// it cannot ask for one again.
pub const MOST_VIEW_TABLE_ROWS: u32 = 4_096;

/// The most changes of its tables that a view module makes in one frame. A page of 20 rows with 12
/// cells and a key each has 260 changes.
pub const MOST_TABLE_WRITES: usize = 1_024;

/// The answer of a function of a view module when a name, a number or a text breaks a rule.
pub const VIEW_INVALID: i32 = -1;

/// What a cell of a table shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell<'a> {
    Empty,
    Text(&'a str),
    Number(i64),
    Decimal(f32),
    /// The name of a texture, such as the icon of an item.
    Icon(&'a str),
    /// A line of the game's own texts by its number, such as the name of an item. Each player
    /// reads it in the language of their game.
    Line(u32),
}

impl<'a> Cell<'a> {
    fn put(&self, out: &mut Out<'_>) -> Option<()> {
        match self {
            Self::Empty => out.put(&[0]),
            Self::Text(text) => out.words(1, text, MOST_CELL_BYTES),
            Self::Number(number) => {
                out.put(&[2])?;
                out.put(&number.to_le_bytes())
            }
            Self::Decimal(number) => {
                out.put(&[3])?;
                out.put(&number.to_bits().to_le_bytes())
            }
            Self::Icon(name) => out.words(4, name, MOST_ICON_BYTES),
            Self::Line(line) => {
                out.put(&[5])?;
                out.put(&line.to_le_bytes())
            }
        }
    }

    fn take(input: &mut In<'a>) -> Option<Self> {
        Some(match input.byte()? {
            0 => Self::Empty,
            1 => Self::Text(input.words(MOST_CELL_BYTES)?),
            2 => Self::Number(i64::from_le_bytes(input.take()?)),
            3 => {
                let number = f32::from_bits(u32::from_le_bytes(input.take()?));
                number.is_finite().then_some(Self::Decimal(number))?
            }
            4 => Self::Icon(input.words(MOST_ICON_BYTES)?),
            5 => Self::Line(u32::from_le_bytes(input.take()?)),
            _ => return None,
        })
    }
}

/// Whether `text` can name a table, a value or a control. It has 1 to [`MOST_NAME_BYTES`]
/// letters, digits, `_`, `-` and `.`.
pub fn is_name(text: &str) -> bool {
    let is_right = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    (1..=MOST_NAME_BYTES).contains(&text.len()) && text.bytes().all(is_right)
}

/// The mod and the name of a screen, such as `my-mod` and `market_terminal`.
pub fn screen_parts(name: &str) -> Option<(&str, &str)> {
    let (owner, own) = name.split_once(':')?;
    let is_right = name.len() <= MOST_SCREEN_NAME_BYTES && !owner.is_empty() && is_name(own);
    is_right.then_some((owner, own))
}

/// Bytes that are written from the front.
struct Out<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl Out<'_> {
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.len.checked_add(bytes.len())?;
        self.bytes.get_mut(self.len..end)?.copy_from_slice(bytes);
        self.len = end;
        Some(())
    }

    fn words(&mut self, kind: u8, text: &str, most: usize) -> Option<()> {
        let len = u8::try_from(text.len()).ok()?;
        if text.len() > most {
            return None;
        }
        self.put(&[kind, len])?;
        self.put(text.as_bytes())
    }
}

/// Bytes that are read from the front.
#[derive(Debug, Clone, Copy, PartialEq)]
struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn cut(&mut self, len: usize) -> Option<&'a [u8]> {
        let (front, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(front)
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.cut(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn words(&mut self, most: usize) -> Option<&'a str> {
        let len = usize::from(self.byte()?);
        if len > most {
            return None;
        }
        core::str::from_utf8(self.cut(len)?).ok()
    }
}

/// Some rows of a table, as they are sent. A mod makes one with [`PageWriter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page<'a> {
    pub table: &'a str,
    /// The number of the first row in the table, counted from 0.
    pub first: u32,
    /// How many rows the whole table has.
    pub total: u32,
    count: u16,
    rows: In<'a>,
}

/// A row of a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row<'a> {
    /// The number that the mod gave the row. A click on the row comes back with it.
    pub key: i64,
    count: u8,
    cells: In<'a>,
}

impl<'a> Page<'a> {
    /// Reads a page. `None` when anything in it breaks a rule.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() > MOST_PAGE_BYTES {
            return None;
        }
        let mut input = In(bytes);
        let table = input.words(MOST_NAME_BYTES).filter(|name| is_name(name))?;
        let first = u32::from_le_bytes(input.take()?);
        let total = u32::from_le_bytes(input.take()?);
        let count = u16::from_le_bytes(input.take()?);
        let end = first.checked_add(u32::from(count))?;
        if usize::from(count) > MOST_PAGE_ROWS || total > MOST_TABLE_ROWS || end > total {
            return None;
        }
        let page = Self {
            table,
            first,
            total,
            count,
            rows: input,
        };
        for _ in 0..count {
            Row::take(&mut input)?;
        }
        input.0.is_empty().then_some(page)
    }

    pub fn rows(&self) -> impl Iterator<Item = Row<'a>> {
        let mut rows = self.rows;
        (0..self.count).map_while(move |_| Row::take(&mut rows))
    }
}

impl<'a> Row<'a> {
    fn take(input: &mut In<'a>) -> Option<Self> {
        let key = i64::from_le_bytes(input.take()?);
        let count = input.byte()?;
        if usize::from(count) > MOST_CELLS {
            return None;
        }
        let cells = *input;
        for _ in 0..count {
            Cell::take(input)?;
        }
        Some(Self { key, count, cells })
    }

    pub fn cells(&self) -> impl Iterator<Item = Cell<'a>> {
        let mut cells = self.cells;
        (0..self.count).map_while(move |_| Cell::take(&mut cells))
    }
}

/// Writes a [`Page`] into the memory of a mod.
pub struct PageWriter<'a> {
    out: Out<'a>,
    /// Where the number of the rows is.
    count_at: usize,
    count: u16,
}

impl<'a> PageWriter<'a> {
    /// Begins a page of `table` with the row number `first`. The whole table has `total` rows.
    /// `None` when a number or the name breaks a rule, or when `room` is too small.
    pub fn new(room: &'a mut [u8], table: &str, first: u32, total: u32) -> Option<Self> {
        if !is_name(table) || total > MOST_TABLE_ROWS || first > total {
            return None;
        }
        let end = room.len().min(MOST_PAGE_BYTES);
        let mut out = Out {
            bytes: &mut room[..end],
            len: 0,
        };
        out.put(&[table.len() as u8])?;
        out.put(table.as_bytes())?;
        out.put(&first.to_le_bytes())?;
        out.put(&total.to_le_bytes())?;
        let count_at = out.len;
        out.put(&[0; 2])?;
        Some(Self {
            out,
            count_at,
            count: 0,
        })
    }

    /// Adds a row. `false` when it does not fit any more, or when a cell breaks a rule. The page
    /// then stays as it was.
    pub fn row(&mut self, key: i64, cells: &[Cell<'_>]) -> bool {
        if usize::from(self.count) == MOST_PAGE_ROWS || cells.len() > MOST_CELLS {
            return false;
        }
        let before = self.out.len;
        let mut put = || {
            self.out.put(&key.to_le_bytes())?;
            self.out.put(&[cells.len() as u8])?;
            (cells.iter()).try_for_each(|cell| cell.put(&mut self.out))
        };
        let is_in = put().is_some();
        if is_in {
            self.count += 1;
        } else {
            self.out.len = before;
        }
        is_in
    }

    /// The bytes of the page.
    pub fn finish(self) -> &'a [u8] {
        let Self {
            out,
            count_at,
            count,
        } = self;
        let bytes = &mut out.bytes[..out.len];
        bytes[count_at..count_at + 2].copy_from_slice(&count.to_le_bytes());
        bytes
    }
}

/// A player who has a screen open, as [`sim_screens::viewers`] gives it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Viewer {
    /// The character of the player.
    pub who: u32,
    /// What the screen is about, such as the terminal that the player used. It is
    /// [`crate::NO_ID`] when it is about nothing.
    pub about: u32,
}

impl Viewer {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..4].copy_from_slice(&self.who.to_le_bytes());
        out[4..].copy_from_slice(&self.about.to_le_bytes());
        out
    }
}

/// What a player sees of a table now, as a view module reads it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TableState {
    /// The key of the row that the player chose. It is 0 without one.
    pub chosen_key: i64,
    /// How many rows the table has.
    pub rows: u32,
    /// The first row that the player sees, and how many of them.
    pub first: u32,
    pub shown: u32,
    /// The number of the row that the player chose, counted from 0. It is -1 without one.
    pub chosen: i32,
}

impl TableState {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..8].copy_from_slice(&self.chosen_key.to_le_bytes());
        let rest = [self.rows, self.first, self.shown, self.chosen as u32];
        for (to, number) in out[8..].as_chunks_mut::<4>().0.iter_mut().zip(rest) {
            *to = number.to_le_bytes();
        }
        out
    }
}

/// The functions of the host, for a module or a script that runs on it. They return the
/// negative error codes of `crate::wasm` on failure.
///
/// The host carries the changes out at the end of the tick. When one is not possible, the mod
/// hears `change.refused` with the change `screen`.
#[cfg(target_arch = "wasm32")]
pub mod sim_screens {
    use super::Viewer;
    use crate::NO_ID;
    use crate::interop::{MOST_VALUE_BYTES, Value};
    use crate::wasm::SIM_ERR_INVALID_CMD;

    #[link(wasm_import_module = "kjk_view_tables_v1")]
    unsafe extern "C" {
        #[link_name = "open_screen"]
        fn ask_open(who: u32, name: *const u8, name_len: u32, about: u32) -> i32;
        #[link_name = "close_screen"]
        fn ask_close(who: u32) -> i32;
        fn set_screen_value(
            who: u32,
            key: *const u8,
            key_len: u32,
            value: *const u8,
            value_len: u32,
        ) -> i32;
        #[link_name = "send_page"]
        fn ask_send(who: u32, page: *const u8, page_len: u32) -> i32;
        fn list_viewers(name: *const u8, name_len: u32, out: *mut Viewer, most: u32) -> i32;
    }

    fn asked(code: i32) -> Result<(), i32> {
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Asks that a screen opens for the player of the character `who`. A name such as `market`
    /// is a screen of the mod itself, and `other-mod:market` is one of another mod. `about` is
    /// the object that the screen belongs to, such as a terminal. The mod gets it back with
    /// everything that the player does on the screen.
    pub fn open(who: u32, name: &str, about: Option<u32>) -> Result<(), i32> {
        let about = about.unwrap_or(NO_ID);
        // SAFETY: the host defines the import with this signature and reads the name.
        asked(unsafe { ask_open(who, name.as_ptr(), name.len() as u32, about) })
    }

    /// Asks that the screen of a mod closes that the player of `who` has open.
    pub fn close(who: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_close(who) })
    }

    /// Asks that the player of `who` sees a value on the mod's screens. The screen shows it with
    /// `bind_text = "mod:<id of the mod>:<key>"`.
    pub fn set_value(who: u32, key: &str, value: Value<'_>) -> Result<(), i32> {
        let mut bytes = [0; MOST_VALUE_BYTES];
        let len = value.encode(&mut bytes).ok_or(SIM_ERR_INVALID_CMD)?;
        // SAFETY: the host defines the import with this signature. It reads the key and the
        // value, which live until the call is over.
        asked(unsafe {
            set_screen_value(
                who,
                key.as_ptr(),
                key.len() as u32,
                bytes.as_ptr(),
                len as u32,
            )
        })
    }

    /// Asks that the player of `who` gets a page (`super::PageWriter`).
    pub fn send_page(who: u32, page: &[u8]) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and reads the page.
        asked(unsafe { ask_send(who, page.as_ptr(), page.len() as u32) })
    }

    /// The players who have this screen open. A mod whose numbers change by themselves sends
    /// them new pages.
    pub fn viewers<'a>(name: &str, all: &'a mut [Viewer]) -> Result<&'a [Viewer], i32> {
        // SAFETY: the host defines the import with this signature. It reads the name and writes
        // at most `all.len()` rows.
        let count = unsafe {
            list_viewers(
                name.as_ptr(),
                name.len() as u32,
                all.as_mut_ptr(),
                all.len() as u32,
            )
        };
        asked(count)?;
        Ok(&all[..count as usize])
    }
}

/// The functions for a view module. They return the negative codes of `crate::view` on failure.
#[cfg(target_arch = "wasm32")]
pub mod view_screens {
    use super::{Cell, TableState, VIEW_INVALID};

    #[link(wasm_import_module = "kjk_view_tables_v1")]
    unsafe extern "C" {
        #[link_name = "open_screen"]
        fn open_own(name: *const u8, name_len: u32) -> i32;
        #[link_name = "close_screen"]
        fn close_own() -> i32;
        fn read_open_screen(out: *mut u8, out_cap: u32) -> i32;
        fn bus_set_table_len(table: *const u8, table_len: u32, rows: u32) -> i32;
        fn bus_set_row_key(table: *const u8, table_len: u32, row: u32, key: i64) -> i32;
        fn bus_set_cell_text(
            table: *const u8,
            table_len: u32,
            row: u32,
            column: u32,
            text: *const u8,
            text_len: u32,
        ) -> i32;
        fn bus_set_cell_icon(
            table: *const u8,
            table_len: u32,
            row: u32,
            column: u32,
            name: *const u8,
            name_len: u32,
        ) -> i32;
        fn bus_set_cell_num(
            table: *const u8,
            table_len: u32,
            row: u32,
            column: u32,
            number: f32,
        ) -> i32;
        fn read_table(table: *const u8, table_len: u32, out: *mut TableState) -> i32;
    }

    fn done(code: i32) -> Result<(), i32> {
        if code < 0 { Err(code) } else { Ok(()) }
    }

    /// Opens a screen of the mod itself.
    pub fn open(name: &str) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and reads the name.
        done(unsafe { open_own(name.as_ptr(), name.len() as u32) })
    }

    /// Closes the screen of the mod that is open.
    pub fn close() -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        done(unsafe { close_own() })
    }

    /// The name of the mod's own screen that is open.
    pub fn open_one(room: &mut [u8]) -> Result<Option<&str>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most
        // `room.len()` bytes.
        let len = unsafe { read_open_screen(room.as_mut_ptr(), room.len() as u32) };
        done(len)?;
        let name = core::str::from_utf8(&room[..len as usize]);
        Ok(name.ok().filter(|name| !name.is_empty()))
    }

    /// Says how many rows a table of the mod has. The rows that are there keep their cells. More
    /// than [`MOST_VIEW_TABLE_ROWS`](super::MOST_VIEW_TABLE_ROWS) rows are an error.
    pub fn set_len(table: &str, rows: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and reads the name.
        done(unsafe { bus_set_table_len(table.as_ptr(), table.len() as u32, rows) })
    }

    /// Gives a row the number that comes back with a click on it. [`set_len`] comes first, because
    /// a row past the end of the table is left out without an error. A row that no table of a view
    /// module can have ([`MOST_VIEW_TABLE_ROWS`](super::MOST_VIEW_TABLE_ROWS)) is an error.
    pub fn set_key(table: &str, row: u32, key: i64) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and reads the name.
        done(unsafe { bus_set_row_key(table.as_ptr(), table.len() as u32, row, key) })
    }

    /// Fills a cell of a table of the mod. The same rules as in [`set_key`] count for the row. A
    /// view module cannot use [`Cell::Line`].
    pub fn set_cell(table: &str, (row, column): (u32, u32), cell: Cell<'_>) -> Result<(), i32> {
        let (name, len) = (table.as_ptr(), table.len() as u32);
        // SAFETY: the host defines the imports with these signatures. It reads the names and the
        // text, which live until the call is over.
        done(unsafe {
            match cell {
                Cell::Empty => bus_set_cell_text(name, len, row, column, name, 0),
                Cell::Text(text) => {
                    bus_set_cell_text(name, len, row, column, text.as_ptr(), text.len() as u32)
                }
                Cell::Icon(icon) => {
                    bus_set_cell_icon(name, len, row, column, icon.as_ptr(), icon.len() as u32)
                }
                Cell::Number(number) => bus_set_cell_num(name, len, row, column, number as f32),
                Cell::Decimal(number) => bus_set_cell_num(name, len, row, column, number),
                Cell::Line(_) => VIEW_INVALID,
            }
        })
    }

    /// What the player sees of a table. `None` when nobody filled it yet.
    pub fn table(table: &str) -> Result<Option<TableState>, i32> {
        let mut state = TableState::default();
        // SAFETY: the host defines the import with this signature. It reads the name and writes
        // one row.
        let is_there = unsafe { read_table(table.as_ptr(), table.len() as u32, &raw mut state) };
        done(is_there)?;
        Ok((is_there != 0).then_some(state))
    }
}
