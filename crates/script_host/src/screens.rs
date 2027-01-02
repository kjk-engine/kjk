//! The functions of `kjk.view_tables@1` for scripts. They have the same names as for WASM modules
//! (`mod_abi::screens`).

use rhai::{Array, Dynamic, Engine, ImmutableString, Map};
use sim_core::SimId;
use sim_core::campaign::Request;
use sim_core::screens::{
    Cell, MOST_CELL_BYTES, MOST_CELLS, MOST_ICON_BYTES, MOST_NAME_BYTES, MOST_PAGE_BYTES,
    MOST_PAGE_ROWS, MOST_TABLE_ROWS, PageWriter, SCREENS_CAPABILITY, ScreenRequest, is_name,
    whole_name,
};

use crate::bridge::{actor, charge, dynamic_to_kv, require_cap, rhai_err, u32_arg, with_cx_ref};
use crate::campaign::{Answer, Described, ask, campaign, maybe, row, whole};
use crate::module::ScriptCaps;

/// The names of all functions, for the error of a script that has not declared the capability.
pub(crate) const NAMES: [&str; 5] = [
    "open_screen",
    "close_screen",
    "set_screen_value",
    "send_page",
    "list_viewers",
];

fn require(fn_name: &str) -> Answer<()> {
    require_cap(|caps| caps.screens, fn_name, SCREENS_CAPABILITY)
}

/// Gives the functions to a script engine whose mod has the capability.
pub(crate) fn register(engine: &mut Engine, caps: ScriptCaps) {
    if !caps.screens {
        return;
    }
    engine.register_fn("open_screen", |who: i64, name: ImmutableString| {
        open_screen(who, &name, &Dynamic::UNIT)
    });
    engine.register_fn(
        "open_screen",
        |who: i64, name: ImmutableString, about: Dynamic| open_screen(who, &name, &about),
    );
    engine.register_fn("close_screen", |who: i64| {
        require("close_screen")?;
        asks(ScreenRequest::Close { who: person(who)? })
    });
    engine.register_fn(
        "set_screen_value",
        |who: i64, key: ImmutableString, value: Dynamic| {
            require("set_screen_value")?;
            if !is_name(&key) {
                return Err(wrong_name(&key));
            }
            asks(ScreenRequest::Value {
                who: person(who)?,
                key: key.to_string(),
                value: dynamic_to_kv(value)?,
            })
        },
    );
    engine.register_fn("send_page", send_page);
    engine.register_fn("list_viewers", |name: ImmutableString| {
        require("list_viewers")?;
        let name = screen(&name)?;
        let all = campaign(|campaign| campaign.viewers(&name))?;
        charge(all.len() * 2)?;
        let rows = all.into_iter().map(|(who, about)| {
            let about = maybe(about.map(|about| about.0));
            row([("who", whole(who.0)), ("about", about)])
        });
        Ok::<_, Box<rhai::EvalAltResult>>(rows.collect::<Array>())
    });
}

fn asks(request: ScreenRequest) -> Answer<()> {
    ask(Request::Screen(request))
}

fn person(who: i64) -> Answer<SimId> {
    Ok(SimId(u32_arg(who, "who")?))
}

fn wrong_name(name: &str) -> Box<rhai::EvalAltResult> {
    rhai_err(format!(
        "{name:?} is no name. A name has 1 to {MOST_NAME_BYTES} letters, digits, `_`, `-` and `.`"
    ))
}

/// The name of a screen with the mod that has it.
fn screen(name: &str) -> Answer<String> {
    with_cx_ref(|cx| whole_name(cx.mod_id(), name))?.ok_or_else(|| wrong_name(name))
}

fn open_screen(who: i64, name: &str, about: &Dynamic) -> Answer<()> {
    require("open_screen")?;
    asks(ScreenRequest::Open {
        who: person(who)?,
        screen: screen(name)?,
        about: actor(about)?,
    })
}

/// Sends the rows that `page` describes. `table` and `rows` are needed. `total` is the number of
/// the rows of the whole table. Without it the rows of the page are the last ones.
fn send_page(who: i64, page: Map) -> Answer<()> {
    require("send_page")?;
    let page = Described::new(page, "a page", &["table", "first", "total", "rows"])?;
    let (table, rows) = (page.text("table")?, page.list("rows")?);
    if !is_name(&table) {
        return Err(wrong_name(&table));
    }
    if rows.len() > MOST_PAGE_ROWS {
        return Err(rhai_err(format!(
            "a page has at most {MOST_PAGE_ROWS} rows"
        )));
    }
    let first = page.whole("first")?;
    let end = first.saturating_add(rows.len() as u32);
    let total = if page.has("total") {
        page.whole("total")?
    } else {
        end
    };
    if end > total || total > MOST_TABLE_ROWS {
        return Err(rhai_err(format!(
            "a table has at most {MOST_TABLE_ROWS} rows, and `total` counts all of them"
        )));
    }
    let mut room = [0; MOST_PAGE_BYTES];
    let writer = PageWriter::new(&mut room, &table, first, total);
    let mut writer = writer.ok_or_else(|| rhai_err("the page is too large"))?;
    for row in rows {
        put_row(&mut writer, row)?;
    }
    let bytes = writer.finish();
    charge(bytes.len().div_ceil(size_of::<u64>()))?;
    asks(ScreenRequest::Page {
        who: person(who)?,
        page: bytes.into(),
    })
}

/// What a script gave for a cell.
enum Given {
    Empty,
    Text(ImmutableString),
    Number(i64),
    Decimal(f32),
    Icon(String),
    Line(u32),
}

/// Adds a row such as `#{ key: 7, cells: ["Bread", 12] }`.
fn put_row(writer: &mut PageWriter<'_>, row: Dynamic) -> Answer<()> {
    let row = row.try_cast::<Map>();
    let row = row.ok_or_else(|| rhai_err("a row is a map with `key` and `cells`"))?;
    let row = Described::new(row, "a row", &["key", "cells"])?;
    let key = row.number("key")?;
    let cells = row.list("cells")?;
    if cells.len() > MOST_CELLS {
        return Err(rhai_err(format!("a row has at most {MOST_CELLS} cells")));
    }
    let given = cells.into_iter().map(given).collect::<Answer<Vec<_>>>()?;
    let cells: Vec<Cell<'_>> = (given.iter())
        .map(|given| match given {
            Given::Empty => Cell::Empty,
            Given::Text(text) => Cell::Text(text),
            Given::Number(number) => Cell::Number(*number),
            Given::Decimal(number) => Cell::Decimal(*number),
            Given::Icon(name) => Cell::Icon(name),
            Given::Line(line) => Cell::Line(*line),
        })
        .collect();
    if writer.row(key, &cells) {
        return Ok(());
    }
    Err(rhai_err(format!(
        "the page is longer than {MOST_PAGE_BYTES} bytes. Send fewer rows"
    )))
}

/// Reads a cell: a text, a number, `()` for nothing, `#{ icon: "name" }` for a picture, or
/// `#{ line: 1234 }` for a text of the game.
fn given(cell: Dynamic) -> Answer<Given> {
    if cell.is_unit() {
        return Ok(Given::Empty);
    }
    if let Ok(number) = cell.as_int() {
        return Ok(Given::Number(number));
    }
    if let Ok(number) = cell.as_float() {
        let is_number = number.is_finite();
        return (is_number.then_some(Given::Decimal(number)))
            .ok_or_else(|| rhai_err("a cell has a number that is not finite"));
    }
    if let Some(text) = cell.read_lock::<ImmutableString>() {
        return if text.len() > MOST_CELL_BYTES {
            Err(rhai_err(format!(
                "the text of a cell has at most {MOST_CELL_BYTES} bytes"
            )))
        } else {
            Ok(Given::Text(text.clone()))
        };
    }
    let map = cell.try_cast::<Map>();
    let map = map.ok_or_else(|| rhai_err("a cell is a text, a number, an icon or a line"))?;
    let map = Described::new(map, "a cell", &["icon", "line"])?;
    if map.has("line") {
        return Ok(Given::Line(map.whole("line")?));
    }
    let icon = map.text("icon")?;
    if icon.len() > MOST_ICON_BYTES {
        return Err(rhai_err(format!(
            "the name of an icon has at most {MOST_ICON_BYTES} bytes"
        )));
    }
    Ok(Given::Icon(icon))
}
