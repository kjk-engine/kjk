//! The screens of mods in the running game (`kjk.view_tables@1`, docs/modding-sdk/screens.md).
//!
//! The host opens a screen for this player, or the player opens it with a key, or a view module
//! does. The game then shows the file `ui/screens/<name>.toml` of the mod
//! (`ui::screens::mod_screen`), keeps the rows and the values that come from the host, and tells
//! the host what the player does. The host does not know what the files say.

use bevy::prelude::*;
use sim::KvValue;
use sim::Seat;
use sim::action::{Action, ScreenUse, TableRow as RowOfTable};
use sim::notice::ModScreen as News;
use ui::bus::BusValue;
use ui::intent::ScreenAct;
use ui::screen::ScreenId;
use ui::screen_files::{Cursor, Pause, ScreenFile};
use ui::screens::mod_screen::{ModScreen, ModScreenView};
use ui::tables::{Table, TableCell, TableRow};

use crate::loot::Outgoing;
use crate::sim_host::{OwnSeat, PresentedSnapshot, WorldHere};
use crate::ui_view::Ui;

/// The most tables of one mod that the game keeps.
const MOST_TABLES: usize = 32;

// `ui` does not know `mod_abi`, so each of them has the number. A view module can fill every row
// that the function takes.
const _: () =
    assert!(mod_abi::screens::MOST_VIEW_TABLE_ROWS as usize == ui::tables::MOST_KEPT_ROWS);

/// What a screen of a mod wants next. The game carries it out once a frame, in the order in which
/// it came.
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    /// The host sent it.
    Host(News),
    /// The player or a view module opens the screen with this name, such as `my-mod:market`.
    Open(String),
    /// A view module of this mod closes the screen of its mod.
    #[cfg(feature = "wasm-mods")]
    Close(String),
}

/// The screens of the mods that are on, and the one that is open.
#[derive(Resource, Default)]
pub struct ModScreens {
    files: Vec<ScreenFile>,
    /// What the files were read from: the campaign and the state of the interface's files.
    read_at: Option<(vfs::Game, u64)>,
    pub wishes: Vec<Wish>,
    open: Option<Open>,
}

/// The screen that is open.
struct Open {
    /// Only a view module asks for it.
    #[cfg(feature = "wasm-mods")]
    id: String,
    cursor: Cursor,
    /// The values that the host sent, by their mod and name. They go when the screen closes.
    values: Vec<(String, String)>,
    /// This player called a break as the screen opened (`Pause::HostPause`).
    is_on_break: bool,
    /// Another screen or the console is in front of it. The mouse belongs to that one.
    is_covered: bool,
}

impl ModScreens {
    /// The screen that the input `input` of the mod `mod_id` opens.
    pub fn opened_by(&self, mod_id: &str, input: &str) -> Option<&ScreenFile> {
        self.files.iter().find(|file| {
            let own = file.open_input.as_deref();
            file.owner().eq_ignore_ascii_case(mod_id)
                && own.is_some_and(|own| own.eq_ignore_ascii_case(input))
        })
    }

    /// Opens the screen that belongs to an input of a mod. Whether there is one.
    pub fn open_with(&mut self, mod_id: &str, input: &str) -> bool {
        let id = self.opened_by(mod_id, input).map(|file| file.id.clone());
        let is_one = id.is_some();
        self.wishes.extend(id.map(Wish::Open));
        is_one
    }

    /// What the mouse does while the screen of a mod is open and no other screen is in front of it.
    fn cursor(&self) -> Option<Cursor> {
        let open = self.open.as_ref().filter(|open| !open.is_covered);
        open.map(|open| open.cursor)
    }

    /// Whether the mouse is hidden and held, and whether it turns the camera meanwhile. The
    /// player holds the right button or not (`is_right_held`).
    pub fn holds_mouse(&self, is_right_held: bool) -> (bool, bool) {
        match self.cursor() {
            Some(Cursor::Locked) => (true, false),
            Some(Cursor::FreeRmbLook) => (is_right_held, is_right_held),
            Some(Cursor::Free) | None => (false, false),
        }
    }

    /// The screen `my-mod:market` is open, and the mouse does what `cursor` says.
    #[cfg(all(feature = "probes", feature = "wasm-mods"))]
    pub(crate) fn with_open(cursor: Cursor) -> Self {
        let open = Open {
            id: "my-mod:market".to_string(),
            cursor,
            values: Vec::new(),
            is_on_break: false,
            is_covered: false,
        };
        Self {
            open: Some(open),
            ..Self::default()
        }
    }

    /// The name of the screen that is open, with its mod.
    #[cfg(feature = "wasm-mods")]
    pub fn open_screen(&self) -> Option<&str> {
        self.open.as_ref().map(|open| open.id.as_str())
    }

    fn read(&mut self, ui: &Ui) {
        if let Some(assets) = &ui.assets
            && self.is_outdated(ui)
        {
            self.read_at = Some((assets.game, assets.layout_generation()));
            self.files = assets.mod_screens();
        }
    }

    /// Whether the files were read for another campaign, or before the files of the interface
    /// changed.
    fn is_outdated(&self, ui: &Ui) -> bool {
        let now = ui.assets.as_ref();
        now.is_some_and(|now| self.read_at != Some((now.game, now.layout_generation())))
    }
}

pub struct ModScreensPlugin;

impl Plugin for ModScreensPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ModScreens>().add_systems(
            Update,
            (
                show.run_if(has_news)
                    .after(crate::script_screens::Opened)
                    .before(crate::ui_view::Stepped),
                note_closed
                    .run_if(is_open)
                    .after(crate::ui_view::Stepped)
                    .before(crate::ui_view::HudEventsDispatched),
            ),
        );
    }
}

/// Whether [`show`] has something to do: the files of another campaign, a wish, or a screen that
/// stayed open when the game ended.
fn has_news(screens: Res<ModScreens>, ui: Option<Res<Ui>>, own: Option<Res<OwnSeat>>) -> bool {
    !screens.wishes.is_empty()
        || own.is_none() && screens.open.is_some()
        || ui.is_some_and(|ui| screens.is_outdated(&ui))
}

/// Whether a screen of a mod is open ([`note_closed`]).
fn is_open(screens: Res<ModScreens>) -> bool {
    screens.open.is_some()
}

/// What the host hears of an act of the player.
pub(crate) fn used(act: ScreenAct) -> Action {
    let used = match act {
        ScreenAct::Ask { table, first, rows } => ScreenUse::Ask { table, first, rows },
        ScreenAct::Press {
            control,
            row,
            number,
        } => ScreenUse::Press {
            control,
            row: row.map(|(table, key)| RowOfTable { table, key }),
            number,
        },
    };
    Action::UseScreen(Box::new(used))
}

/// A value of the host as the interface shows it. Bytes have no look.
fn shown_value(value: KvValue) -> Option<BusValue> {
    Some(match value {
        KvValue::Bool(value) => BusValue::Bool(value),
        KvValue::Int(value) => BusValue::Int(value),
        KvValue::Float(bits) => BusValue::Float(f32::from_bits(bits)),
        KvValue::Str(text) => BusValue::Text(text),
        KvValue::Bytes(_) => return None,
    })
}

/// Puts the rows of a page of the host in the tables. A page with a fault changes nothing.
pub(crate) fn take_page(tables: &mut ui::tables::Tables, mod_id: &str, page: &[u8]) -> Option<()> {
    use mod_abi::screens::{Cell, Page};
    let page = Page::read(page)?;
    let cell = |cell: Cell<'_>| match cell {
        Cell::Empty => TableCell::Empty,
        Cell::Text(text) => TableCell::Text(text.to_string()),
        Cell::Number(number) => TableCell::Number(number),
        Cell::Decimal(number) => TableCell::Decimal(number),
        Cell::Icon(name) => TableCell::Icon(name.to_ascii_lowercase()),
        Cell::Line(line) => TableCell::Line(line),
    };
    let rows = page.rows().map(|row| TableRow {
        key: row.key,
        cells: row.cells().map(cell).collect(),
    });
    let rows: Vec<TableRow> = rows.collect();
    if let Some(table) = table_of(tables, mod_id, page.table) {
        table.take(page.first as usize, page.total as usize, rows);
    }
    Some(())
}

/// A table of a mod to write in. A mod can have [`MOST_TABLES`] of them.
fn table_of<'a>(
    tables: &'a mut ui::tables::Tables,
    mod_id: &str,
    name: &str,
) -> Option<&'a mut Table> {
    let is_there = tables.get(mod_id, name).is_some();
    (is_there || tables.count_of(mod_id) < MOST_TABLES).then(|| tables.of(mod_id, name))
}

/// Shows the screen `id`. It takes the place of another screen of a mod.
fn open(ui: &mut Ui, screens: &mut ModScreens, id: &str) -> Option<Pause> {
    let Some(file) = screens.files.iter().find(|file| file.id == id) else {
        warn!(target: "mods", screen = id, "no mod has this screen (ui/screens/<name>.toml)");
        return None;
    };
    let (cursor, pause) = (file.cursor, file.pause);
    ui.vm.mod_screen = Some(ModScreenView {
        id: file.id.clone(),
        title: file.title.clone(),
        close_on_esc: file.close_on_esc,
        is_live: file.pause == Pause::None,
    });
    ui.stack.close(ModScreen::NAME);
    if !ui.stack.open(ModScreen::NAME, &ui.vm) {
        return None;
    }
    let before = screens.open.take();
    let values = before
        .as_ref()
        .map_or_else(Vec::new, |open| open.values.clone());
    screens.open = Some(Open {
        #[cfg(feature = "wasm-mods")]
        id: id.to_string(),
        cursor,
        values,
        is_on_break: before.is_some_and(|open| open.is_on_break),
        is_covered: false,
    });
    Some(pause)
}

/// Forgets what the host sent for the screen that was open.
fn forget(ui: &mut Ui, open: &Open) {
    for (mod_id, key) in &open.values {
        ui.vm.bus.remove_mod(mod_id, key);
    }
    ui.vm.tables.drop_sent();
    ui.vm.mod_screen = None;
}

/// The player's own seat, the world that runs on this computer and what the player sees of it.
type Here<'w> = (
    Option<Res<'w, OwnSeat>>,
    Option<Res<'w, WorldHere>>,
    Option<Res<'w, PresentedSnapshot>>,
);

fn show(
    mut screens: ResMut<ModScreens>,
    mut ui: ResMut<Ui>,
    mut outgoing: ResMut<Outgoing>,
    (own, here, presented): Here<'_>,
) {
    let (screens, ui) = (&mut *screens, &mut *ui);
    let Some(own) = own else {
        // The game is over. The menu has closed the screens.
        if screens.open.is_some() || !screens.wishes.is_empty() {
            screens.open = None;
            screens.wishes.clear();
            ui.vm.tables.clear();
            ui.vm.mod_screen = None;
        }
        return;
    };
    screens.read(ui);
    if ui.assets.is_none() {
        return;
    }
    for wish in std::mem::take(&mut screens.wishes) {
        let opened = match wish {
            Wish::Host(News::Open { screen }) => open(ui, screens, &screen),
            Wish::Open(screen) => {
                let pause = open(ui, screens, &screen);
                if pause.is_some() {
                    let used = ScreenUse::Opened { screen };
                    outgoing.0.push(Action::UseScreen(Box::new(used)));
                }
                pause
            }
            Wish::Host(News::Close) => {
                // The host knows that the screen is closed.
                ui.stack.close(ModScreen::NAME);
                if let Some(open) = screens.open.take() {
                    end_break(&open, own.0, presented.as_deref(), &mut outgoing);
                    forget(ui, &open);
                }
                None
            }
            #[cfg(feature = "wasm-mods")]
            Wish::Close(mod_id) => {
                let open = screens.open_screen().unwrap_or("");
                if open
                    .split_once(':')
                    .is_some_and(|(owner, _)| owner == mod_id)
                {
                    ui.stack.close(ModScreen::NAME);
                }
                None
            }
            Wish::Host(News::Value { mod_id, key, value }) => {
                if let (Some(open), Some(value)) = (&mut screens.open, shown_value(value))
                    && ui.vm.bus.set_mod(&mod_id, &key, value)
                {
                    let name = (mod_id, key);
                    if !open.values.contains(&name) {
                        open.values.push(name);
                    }
                }
                None
            }
            Wish::Host(News::Page { mod_id, page }) => {
                let is_open = screens.open.is_some();
                if is_open && take_page(&mut ui.vm.tables, &mod_id, &page).is_none() {
                    warn!(target: "mods", mod_id, "a page of a table does not read");
                }
                None
            }
        };
        let has_others = here.as_ref().is_some_and(|here| !here.alone);
        let is_running =
            (presented.as_ref()).is_some_and(|presented| presented.0.current().paused_by.is_none());
        if opened == Some(Pause::HostPause)
            && has_others
            && own.0 == Seat(0)
            && is_running
            && let Some(open) = screens.open.as_mut().filter(|open| !open.is_on_break)
        {
            open.is_on_break = true;
            outgoing.0.push(Action::Break);
        }
    }
}

/// Ends the break that the screen `open` called, unless another player has called one since.
fn end_break(
    open: &Open,
    own: Seat,
    presented: Option<&PresentedSnapshot>,
    outgoing: &mut Outgoing,
) {
    let by = presented.and_then(|presented| presented.0.current().paused_by);
    if open.is_on_break && by.is_none_or(|by| by == own) {
        outgoing.0.push(Action::Resume);
    }
}

/// Tells the host that the player closed the screen of a mod, and notes whether another screen is in
/// front of it.
pub(crate) fn note_closed(
    mut screens: ResMut<ModScreens>,
    mut ui: ResMut<Ui>,
    mut outgoing: ResMut<Outgoing>,
    (own, presented): (Option<Res<OwnSeat>>, Option<Res<PresentedSnapshot>>),
) {
    if ui.stack.has(ModScreen::NAME) {
        let is_top = ui.stack.top() == Some(ScreenId(ModScreen::NAME));
        let is_covered = !is_top || ui.vm.console.is_some();
        if let Some(open) = &mut screens.open {
            open.is_covered = is_covered;
        }
        return;
    }
    if let Some(open) = screens.open.take() {
        outgoing
            .0
            .push(Action::UseScreen(Box::new(ScreenUse::Closed)));
        let own = own.map_or(Seat(0), |own| own.0);
        end_break(&open, own, presented.as_deref(), &mut outgoing);
        forget(&mut ui, &open);
    }
}

/// What the view modules read of the screens of mods in this frame.
#[cfg(feature = "wasm-mods")]
pub(crate) fn seen(screens: &ModScreens, ui: &Ui) -> wasm_host::ViewScreens {
    use mod_abi::screens::TableState;
    let owner = screens.open_screen().and_then(|id| id.split_once(':'));
    let shown = ui.stack.shown_tables();
    let state = |mod_id: &str, name: &str, table: &Table| {
        let is_own = owner.is_some_and(|(owner, _)| owner == mod_id);
        let list = shown.iter().find(|list| is_own && list.table == name);
        let chosen = list
            .and_then(|list| list.chosen)
            .filter(|row| *row < table.total);
        let number = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
        TableState {
            chosen_key: chosen
                .and_then(|row| table.row(row))
                .map_or(0, |row| row.key),
            rows: number(table.total),
            first: list.map_or(0, |list| number(list.first)),
            shown: list.map_or(0, |list| number(list.shown)),
            chosen: chosen.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1),
        }
    };
    let tables = ui.vm.tables.iter().map(|(mod_id, name, table)| {
        let key = (mod_id.to_string(), name.to_string());
        (key, state(mod_id, name, table))
    });
    wasm_host::ViewScreens {
        open: screens.open_screen().map(str::to_string),
        tables: tables.collect(),
    }
}

/// Carries out what the view module of `mod_id` did with the screens of its mod.
#[cfg(feature = "wasm-mods")]
pub(crate) fn carry_out(
    commands: Vec<wasm_host::ViewScreenCommand>,
    mod_id: &str,
    screens: &mut ModScreens,
    ui: &mut Ui,
) {
    use wasm_host::{TableWrite, ViewCell, ViewScreenCommand};
    for command in commands {
        let (table, write) = match command {
            ViewScreenCommand::Open(id) => {
                screens.wishes.push(Wish::Open(id));
                continue;
            }
            ViewScreenCommand::Close => {
                screens.wishes.push(Wish::Close(mod_id.to_string()));
                continue;
            }
            ViewScreenCommand::Table { table, write } => (table, write),
        };
        let Some(table) = table_of(&mut ui.vm.tables, mod_id, &table) else {
            continue;
        };
        table.own = true;
        match write {
            TableWrite::Len(rows) => table.resize(rows as usize),
            TableWrite::Key { row, key } => {
                if let Some(row) = table.own_row(row as usize) {
                    row.key = key;
                }
            }
            TableWrite::Cell { row, column, cell } => {
                let Some(row) = table.own_row(row as usize) else {
                    continue;
                };
                let column = column as usize;
                if row.cells.len() <= column {
                    row.cells.resize(column + 1, TableCell::Empty);
                }
                row.cells[column] = match cell {
                    ViewCell::Text(text) if text.is_empty() => TableCell::Empty,
                    ViewCell::Text(text) => TableCell::Text(text),
                    ViewCell::Number(number) => TableCell::Decimal(number),
                    ViewCell::Icon(name) => TableCell::Icon(name.to_ascii_lowercase()),
                };
            }
        }
    }
}
