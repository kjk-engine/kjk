//! Checks of the screens of mods in the running game (`mod_screens`): the pages of the host, and
//! what a view module does with the tables of its mod. They need no game files and no window.

use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use mod_abi::screens::{Cell, PageWriter, TableState};
use sim::action::{Action, ScreenUse, TableRow as RowOfTable};
use sim::probe::{Checks, check};
use ui::intent::ScreenAct;
use ui::screen::Stack;
use ui::screen_files::Cursor;
use ui::screens::mod_screen::ModScreen;
use ui::tables::TableCell;
use ui::vm::{ConsoleView, ViewModel};
use wasm_host::{TableWrite, ViewCell, ViewScreenCommand};

use crate::mod_screens::{ModScreens, Wish, carry_out, note_closed, seen, take_page, used};
use crate::ui_view::Ui;

const MOD: &str = "my-mod";

pub fn probes() -> Checks {
    vec![
        ("a page of the host", page()),
        ("a view module fills a table", filled()),
        ("what the host hears", heard()),
        ("the pointer in front of a screen", pointer()),
    ]
}

fn interface() -> Ui {
    Ui::new(
        Stack::new(ui::screens::open),
        None,
        ViewModel::default(),
        true,
    )
}

/// The screen of a mod hides the pointer. The options and the console need it, so it is there while
/// one of them is in front of that screen. It is hidden again when they are closed.
fn pointer() -> Result<String, String> {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(crate::scene::Headless(false))
        .insert_resource(crate::ui_view::UiOpen(true))
        .init_resource::<crate::swallow::Swallowed>()
        .init_resource::<crate::dialogue_view::ReplyInput>()
        .init_resource::<crate::sim_host::CursorState>()
        .init_resource::<crate::loot::Outgoing>()
        .insert_resource(ModScreens::with_open(Cursor::Locked))
        .insert_resource(interface())
        .add_systems(Update, (note_closed, crate::sim_host::grab_cursor).chain());
    let window = (CursorOptions::default(), PrimaryWindow);
    let window = app.world_mut().spawn(window).id();
    let mut is_shown = Vec::new();
    for in_front in ["", "options_in_game", "", "console", ""] {
        let ui = &mut *app.world_mut().resource_mut::<Ui>();
        ui.stack.clear();
        let mut names = vec![ModScreen::NAME];
        ui.vm.console = (in_front == "console").then(ConsoleView::default);
        names.extend(Some(in_front).filter(|name| !name.is_empty() && *name != "console"));
        for name in names {
            if !ui.stack.open(name, &ui.vm) {
                return Err(format!("the screen {name} does not open"));
            }
        }
        app.update();
        let cursor = app.world().get::<CursorOptions>(window);
        is_shown.push(cursor.ok_or("the window is gone")?.visible);
    }
    check(
        is_shown == [false, true, false, true, false],
        format!(
            "the pointer is there with the screen alone, behind the options, alone, behind the console and alone: {is_shown:?}"
        ),
    )
}

/// A page of two rows from the row 20 on goes into the table of its mod. A page that was cut off
/// changes nothing.
fn page() -> Result<String, String> {
    let mut room = [0; 256];
    let mut writer = PageWriter::new(&mut room, "goods", 20, 50).ok_or("no room for a page")?;
    let cells = [
        Cell::Text("Spice"),
        Cell::Icon("IP_Spice"),
        Cell::Number(-4),
    ];
    let is_written = writer.row(-7, &cells) && writer.row(8, &[Cell::Line(1_234)]);
    let bytes = writer.finish().to_vec();
    let mut ui = interface();
    let cut = take_page(&mut ui.vm.tables, MOD, &bytes[..bytes.len() - 3]);
    let is_untouched = cut.is_none() && ui.vm.tables.get(MOD, "goods").is_none();
    let taken = take_page(&mut ui.vm.tables, MOD, &bytes);
    let table = ui.vm.tables.get(MOD, "goods").ok_or("there is no table")?;
    let row = |index| table.row(index).map(|row| (row.key, row.cells.clone()));
    let first = vec![
        TableCell::Text("Spice".to_string()),
        TableCell::Icon("ip_spice".to_string()),
        TableCell::Number(-4),
    ];
    check(
        is_written
            && is_untouched
            && taken.is_some()
            && table.total == 50
            && !table.own
            && row(19).is_none()
            && row(20) == Some((-7, first))
            && row(21) == Some((8, vec![TableCell::Line(1_234)]))
            && ui.vm.tables.get("other-mod", "goods").is_none(),
        format!(
            "{} rows, the row 20 is {:?}, the row 21 is {:?}, and a page that was cut off changed \
             nothing: {is_untouched}",
            table.total,
            row(20),
            row(21)
        ),
    )
}

/// A view module fills a table of its own mod, and reads it in the next frame.
fn filled() -> Result<String, String> {
    let (mut ui, mut screens) = (interface(), ModScreens::default());
    let table = |write| ViewScreenCommand::Table {
        table: "goods".to_string(),
        write,
    };
    let cell = |row, column, cell| table(TableWrite::Cell { row, column, cell });
    let commands = vec![
        ViewScreenCommand::Open("my-mod:market".to_string()),
        table(TableWrite::Len(2)),
        table(TableWrite::Key { row: 1, key: 9 }),
        cell(1, 2, ViewCell::Number(2.5)),
        cell(1, 0, ViewCell::Text("Ore".to_string())),
        // The table has no such row.
        cell(5, 0, ViewCell::Text("Gold".to_string())),
        ViewScreenCommand::Close,
    ];
    carry_out(commands, MOD, &mut screens, &mut ui);
    let wishes = [
        Wish::Open("my-mod:market".to_string()),
        Wish::Close(MOD.to_string()),
    ];
    let table = ui.vm.tables.get(MOD, "goods").ok_or("there is no table")?;
    let row = table.row(1).map(|row| (row.key, row.cells.clone()));
    let cells = vec![
        TableCell::Text("Ore".to_string()),
        TableCell::Empty,
        TableCell::Decimal(2.5),
    ];
    let is_own = table.own;
    let read = seen(&screens, &ui);
    let state = read.tables.get(&(MOD.to_string(), "goods".to_string()));
    let wanted = TableState {
        rows: 2,
        chosen: -1,
        ..TableState::default()
    };
    check(
        screens.wishes == wishes
            && is_own
            && row == Some((9, cells))
            && table.row(5).is_none()
            && read.open.is_none()
            && state == Some(&wanted),
        format!(
            "The module asked for {:?}. The row 1 is {row:?}. The module reads {state:?}.",
            screens.wishes
        ),
    )
}

/// A click on a row reaches the host with the key of the row.
fn heard() -> Result<String, String> {
    let act = used(ScreenAct::Press {
        control: "BTN_BUY".to_string(),
        row: Some(("goods".to_string(), -7)),
        number: 3,
    });
    let wanted = Action::UseScreen(Box::new(ScreenUse::Press {
        control: "BTN_BUY".to_string(),
        row: Some(RowOfTable {
            table: "goods".to_string(),
            key: -7,
        }),
        number: 3,
    }));
    check(act == wanted, format!("{act:?}"))
}
