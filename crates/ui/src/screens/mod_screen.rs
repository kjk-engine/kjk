//! A screen of a mod (`kjk.view_tables@1`), made from the mod's file `ui/screens/<name>.toml`
//! (`screen_files`). The mod runs on the host. The screen tells it which rows it wants to show
//! and what the player pressed, and it shows the rows and the values that the mod sends.

use std::collections::BTreeMap;

use fmt_odyssey::gui::{Control, Gui, Kind};

use crate::components::list_table::ListTable;
use crate::draw::Textures;
use crate::intent::{GameAction, Intent, ScreenAct};
use crate::paint::{Column, ControlState, ListView, Row};
use crate::screen::{Screen, ScreenId, ShownTable};
use crate::screen_files::PREFIX;
use crate::skin::Source;
use crate::vm::ViewModel;

/// The label that shows the title of the screen, unless its file gives it words of its own.
const TITLE: &str = "LBL_TITLE";
/// How many rows the screen asks for at once.
const PAGE_ROWS: usize = 20;
/// How many rows above and below the ones that show are kept ready.
const NEAR_ROWS: usize = 5;
/// How long the screen waits for a page before it asks again, in seconds.
const PATIENCE: f32 = 1.0;
/// The most pages that it waits for at the same time.
const MOST_ASKED: usize = 4;
/// What a mod hears of Back on a screen that Back does not close (`close_on_esc = false`).
const BACK: &str = "back";
/// Back closes such a screen when the player presses it again within this time, in seconds. No
/// fault of a mod can then hold a player on its screen.
const BACK_TWICE: f32 = 2.0;

/// The screen that the game opens next, as `Stack::open("mod_screen")` reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModScreenView {
    /// The mod and the name, such as `my-mod:market`.
    pub id: String,
    pub title: Option<String>,
    pub close_on_esc: bool,
    /// The world goes on behind the screen in a game played alone.
    pub is_live: bool,
}

impl ModScreenView {
    /// The screen of the story stage, which is a layout file of kjk itself.
    fn example() -> Self {
        Self {
            id: "kjk:table_test".to_string(),
            title: Some("Galactic Commodity Exchange".to_string()),
            close_on_esc: true,
            is_live: false,
        }
    }
}

/// A list of the screen.
struct List {
    table: String,
    columns: Vec<Column>,
    /// The first row that shows and how many show.
    window: (usize, usize),
    chosen: Option<usize>,
}

/// A page that the screen waits for.
struct Asked {
    table: String,
    page: usize,
    left: f32,
}

pub struct ModScreen {
    view: ModScreenView,
    layout: String,
    lists: BTreeMap<String, List>,
    /// The list that the player used last. A button speaks of the row that is chosen there.
    used: Option<String>,
    /// What the buttons do besides telling the mod their name.
    events: BTreeMap<String, String>,
    asked: Vec<Asked>,
    /// How long another Back still closes the screen.
    back_again: f32,
}

impl ModScreen {
    pub const NAME: &str = "mod_screen";

    /// The screen that the view model names. Without one it is the example of the story stage.
    pub fn new(vm: &ViewModel) -> Self {
        let view = vm.mod_screen.clone();
        let view = view.unwrap_or_else(ModScreenView::example);
        let is_own = view.id.starts_with(crate::layout_files::PREFIX);
        Self {
            layout: match is_own {
                true => view.id.clone(),
                false => format!("{PREFIX}{}", view.id),
            },
            view,
            lists: BTreeMap::new(),
            used: None,
            events: BTreeMap::new(),
            asked: Vec::new(),
            back_again: 0.0,
        }
    }

    fn owner(&self) -> &str {
        self.view.id.split_once(':').map_or("", |(owner, _)| owner)
    }

    fn list_view(&self, list: &List, vm: &ViewModel) -> ListView {
        let table = vm.tables.get(self.owner(), &list.table);
        let total = table.map_or(0, |table| table.total);
        let start = list.window.0.saturating_sub(NEAR_ROWS).min(total);
        let end = (list.window.0 + list.window.1 + NEAR_ROWS).min(total);
        let row = |index: usize| {
            let cells = table.and_then(|table| table.row(index));
            let cells = cells.into_iter().flat_map(|row| &row.cells);
            Row {
                fields: cells.map(crate::tables::TableCell::field).collect(),
                ..Row::default()
            }
        };
        ListView {
            rows: (start..end).map(row).collect(),
            start,
            total: Some(total),
            columns: list.columns.clone(),
            selected: list.chosen.filter(|row| *row < total),
            ..ListView::default()
        }
    }

    /// The row `index` of the list `tag` as the mod knows it, or the chosen row.
    fn row_of(&self, tag: &str, index: Option<usize>, vm: &ViewModel) -> Option<(String, i64)> {
        let list = self.lists.get(tag)?;
        let index = index.or(list.chosen)?;
        let row = vm.tables.get(self.owner(), &list.table)?.row(index)?;
        Some((list.table.clone(), row.key))
    }

    /// What a press of `tag` does. `number` is the number of the row for a list.
    fn act(
        &self,
        tag: &str,
        row: Option<(String, i64)>,
        index: Option<usize>,
        out: &mut Vec<Intent>,
    ) {
        let mut number = 0;
        let event = self.events.get(tag).map_or("", String::as_str);
        if let Some((input_id, arg)) = crate::bus::parse_view_event(event) {
            // A list tells a view module the number of the row in the table.
            let arg = index
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(arg);
            out.push(Intent::Game(GameAction::ViewEvent { input_id, arg }));
            return;
        }
        match event.strip_prefix("@screen:") {
            Some("close") => return out.push(Intent::Close),
            Some(press) => {
                let given = press.strip_prefix("press:");
                number = given.and_then(|given| given.parse().ok()).unwrap_or(0);
            }
            // The stack sends the press of an input itself (`Entry::activate`).
            None if !event.is_empty() && index.is_none() => return,
            None => {}
        }
        out.push(Intent::Game(GameAction::Screen(ScreenAct::Press {
            control: tag.to_string(),
            row,
            number,
        })));
    }
}

/// What the story stage shows: a market with 40 goods, of which 30 are at hand.
pub(super) fn stand_in(
    _: &mut dyn crate::catalogue::Source,
    vm: &mut ViewModel,
) -> Result<(), String> {
    use crate::tables::{TableCell, TableRow};
    const GOODS: [&str; 5] = ["Spice", "Medicine", "Ore", "Droid parts", "Kolto"];
    vm.mod_screen = Some(ModScreenView::example());
    let row = |number: usize| TableRow {
        key: number as i64,
        cells: vec![
            TableCell::Text(format!("{} {}", GOODS[number % GOODS.len()], number + 1)),
            TableCell::Number(20 + 7 * number as i64),
            TableCell::Decimal(0.25 * number as f32),
        ],
    };
    let goods = vm.tables.of("kjk", "goods");
    goods.take(0, 40, (0..30).map(row).collect());
    let credits = crate::bus::BusValue::Text("1250".to_string());
    vm.bus.set_mod("kjk", "credits", credits);
    Ok(())
}

impl Screen for ModScreen {
    fn id(&self) -> ScreenId {
        ScreenId(Self::NAME)
    }

    fn layout(&self) -> &str {
        &self.layout
    }

    /// Learns the lists and the buttons of the file.
    fn fit_read(&mut self, gui: &mut Gui, _: &mut dyn Textures, _: Source) {
        for control in gui.walk() {
            let event = &control.own.on_press;
            self.events.extend(
                event
                    .iter()
                    .map(|event| (control.tag.clone(), event.clone())),
            );
            let table = (control.component.as_deref())
                .filter(|placed| placed.name == ListTable::NAME && control.kind == Kind::ListBox);
            let Some(placed) = table else {
                continue;
            };
            let list = self.lists.entry(control.tag.clone()).or_insert(List {
                table: String::new(),
                columns: Vec::new(),
                window: (0, PAGE_ROWS),
                chosen: None,
            });
            list.table = ListTable::table(placed).to_string();
            list.columns = ListTable::columns(placed);
            if self.used.is_none() {
                self.used = Some(control.tag.clone());
            }
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let is_titled = control.text.as_ref().is_some_and(|text| {
            !text.text.is_empty() || text.strref.is_some() || control.own.bind_text.is_some()
        });
        ControlState {
            text: (self.view.title.as_deref())
                .filter(|_| control.tag == TITLE && !is_titled)
                .map(crate::strings::bytes),
            list: (self.lists.get(&control.tag)).map(|list| self.list_view(list, vm)),
            ..ControlState::default()
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        let used = self.used.as_deref();
        let row = used.and_then(|list| self.row_of(list, None, vm));
        self.act(tag, row, None, out);
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        self.select(list, index, vm);
        // A row that has not come yet has no key.
        if let Some(row) = self.row_of(list, Some(index), vm) {
            self.act(list, Some(row), Some(index), out);
        }
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if let Some(found) = self.lists.get_mut(list) {
            found.chosen = Some(index);
            self.used = Some(list.to_string());
        }
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        if self.view.close_on_esc || self.back_again > 0.0 {
            out.push(Intent::Close);
            return;
        }
        self.back_again = BACK_TWICE;
        out.push(Intent::Game(GameAction::Screen(ScreenAct::Press {
            control: BACK.to_string(),
            row: None,
            number: 0,
        })));
    }

    fn animate(&mut self, dt: f32, _: Option<&str>) {
        self.back_again = (self.back_again - dt).max(0.0);
        for asked in &mut self.asked {
            asked.left -= dt;
        }
        self.asked.retain(|asked| asked.left > 0.0);
    }

    fn has_tables(&self) -> bool {
        !self.lists.is_empty()
    }

    fn shown_tables(&self) -> Vec<ShownTable> {
        let shown = |list: &List| ShownTable {
            table: list.table.clone(),
            first: list.window.0,
            shown: list.window.1,
            chosen: list.chosen,
        };
        self.lists.values().map(shown).collect()
    }

    fn is_live(&self) -> bool {
        self.view.is_live
    }

    fn shows_rows(
        &mut self,
        list: &str,
        (first, shown): (usize, usize),
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) {
        let owner = self.view.id.split_once(':').map_or("", |(owner, _)| owner);
        let Some(list) = self.lists.get_mut(list) else {
            return;
        };
        list.window = (first, shown);
        let table = vm.tables.get(owner, &list.table);
        // Nobody knows the length of a table before its first page came.
        let wants = |index: usize| table.map_or(index == 0, |table| table.wants(index));
        let near = first.saturating_sub(NEAR_ROWS)..first + shown + NEAR_ROWS;
        // The rows that show come before the ones around them.
        let mut pages: Vec<usize> = (first..first + shown)
            .chain(near)
            .filter(|row| wants(*row))
            .collect();
        for page in &mut pages {
            *page /= PAGE_ROWS;
        }
        self.asked.retain(|asked| {
            let rows = asked.page * PAGE_ROWS..(asked.page + 1) * PAGE_ROWS;
            asked.table != list.table || rows.into_iter().any(wants)
        });
        for page in pages {
            let is_asked = |asked: &Asked| asked.table == list.table && asked.page == page;
            if self.asked.len() >= MOST_ASKED || self.asked.iter().any(is_asked) {
                continue;
            }
            self.asked.push(Asked {
                table: list.table.clone(),
                page,
                left: PATIENCE,
            });
            out.push(Intent::Game(GameAction::Screen(ScreenAct::Ask {
                table: list.table.clone(),
                first: (page * PAGE_ROWS) as u32,
                rows: PAGE_ROWS as u16,
            })));
        }
    }

    fn first_focus(&self) -> Option<&str> {
        self.used.as_deref()
    }

    fn shows_cursor(&self, _: &str) -> bool {
        true
    }
}
