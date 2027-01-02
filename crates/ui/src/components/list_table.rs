//! A list box that shows a table of a mod in columns. The screen that shows it
//! (`screens::mod_screen`) gives its rows. The list box draws them, so this
//! component only holds the options.

use fmt_odyssey::gui::{Component as Placed, Control};
use toml_edit::{Item, Value};

use super::{Component, Opt};
use crate::draw::DrawList;
use crate::layout_files::Tokens;
use crate::paint::{Column, ControlState, Painter, Side};

pub struct ListTable;

impl ListTable {
    pub const NAME: &str = "list_table";
    /// The most columns of a table.
    const MOST_COLUMNS: usize = 12;

    /// The name of the table that the list `placed` shows.
    pub fn table(placed: &Placed) -> &str {
        placed.option("table").unwrap_or("")
    }

    /// The columns of the list `placed`. A list whose file gives none has one.
    pub fn columns(placed: &Placed) -> Vec<Column> {
        let text = placed.option("columns").unwrap_or("1 left");
        let column = |part: &str| {
            let (share, side) = part.split_once(' ')?;
            Some(Column {
                share: share.parse().ok()?,
                side: side_of(side)?,
            })
        };
        text.split(',').filter_map(column).collect()
    }
}

fn side_of(word: &str) -> Option<Side> {
    Some(match word {
        "left" => Side::Left,
        "center" => Side::Centre,
        "right" => Side::Right,
        _ => return None,
    })
}

fn read_table(value: &Item, _: &Tokens) -> Result<String, String> {
    let name = value
        .as_str()
        .filter(|name| crate::screen_files::is_name(name));
    name.map(str::to_string)
        .ok_or("`table` is the name of a table".to_string())
}

fn read_columns(value: &Item, _: &Tokens) -> Result<String, String> {
    let wrong = || {
        format!(
            "`columns` is a list of 1 to {} columns such as {{ width = 2, align = \"right\" }}",
            ListTable::MOST_COLUMNS
        )
    };
    let column = |value: &Value| {
        let table = value.as_inline_table()?;
        if table
            .iter()
            .any(|(key, _)| !["width", "align"].contains(&key))
        {
            return None;
        }
        let width = table.get("width")?;
        let width = width.as_float().or(width.as_integer().map(|n| n as f64))?;
        let side = table.get("align").map_or(Some("left"), Value::as_str)?;
        side_of(side)?;
        (width > 0.0 && width <= 1000.0).then(|| format!("{width} {side}"))
    };
    let list = value.as_array().ok_or_else(wrong)?;
    let columns: Option<Vec<String>> = list.iter().map(column).collect();
    columns
        .filter(|columns| (1..=ListTable::MOST_COLUMNS).contains(&columns.len()))
        .map(|columns| columns.join(","))
        .ok_or_else(wrong)
}

impl Component for ListTable {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn options(&self) -> &'static [Opt] {
        &[
            Opt {
                name: "table",
                sets: "the name of the mod's table that the list shows",
                read: read_table,
            },
            Opt {
                name: "columns",
                sets: "the columns from left to right, each with its `width` as a share of the sum of all widths and with `align` as `left` (the default), `center` or `right`",
                read: read_columns,
            },
        ]
    }

    fn paint(&self, _: &Control, _: &Placed, _: &ControlState, _: &mut Painter, _: &mut DrawList) {}
}
