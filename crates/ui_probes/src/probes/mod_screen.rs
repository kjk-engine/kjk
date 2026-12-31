//! The screens of mods (`screens::mod_screen`): a table that is longer than what the player's
//! game has of it, its columns, what the mod hears, and the files of such screens.

use std::sync::Arc;
use std::time::{Duration, Instant};

use fmt_odyssey::gui::{Component, Control, Gui, Kind};
use vfs::DirIndex;
use vfs::mod_layer::ModLayer;

use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::input::{Key, UiInput};
use crate::intent::{GameAction, Intent, ScreenAct};
use crate::layout_files::{File, Tokens, Words};
use crate::screen::{Frame, Stack};
use crate::screen_files::{self, Cursor, Pause};
use crate::screens::mod_screen::ModScreenView;
use crate::tables::{TableCell, TableRow};
use crate::vm::ViewModel;

const LAYOUT: &str = "modscreen:my-mod:market";
/// The rows of the table on the host.
const GOODS: usize = 1_000;
/// How many rows the list shows, and how tall each one is.
const SHOWN: usize = 10;
const ROW: i32 = 20;

pub fn all() -> Vec<Check> {
    vec![
        check("mod_screen_asks", asks()),
        check("mod_screen_columns", columns()),
        check("mod_screen_presses", presses()),
        check("mod_screen_back", back()),
        check("mod_screen_files", files()),
        check("mod_screen_layer", layer()),
        check("mod_screen_title", title()),
        check("mod_screen_no_value_yet", no_value_yet()),
        check("mod_screen_time", time()),
        check("mod_tables", tables()),
    ]
}

/// A market with a table of three columns that shows `rows` rows, a button and one that closes the
/// screen.
fn market(rows: usize) -> Vec<Control> {
    let option = |key: &str, value: &str| (key.to_string(), value.to_string());
    let list = Control {
        kind: Kind::ListBox,
        proto: Some(Box::new(Control {
            kind: Kind::Label,
            ..button("PROTOITEM", [20, 20, 216, ROW], b"")
        })),
        component: Some(Box::new(Component {
            name: "list_table".to_string(),
            options: vec![
                option("table", "goods"),
                option("columns", "2 left,1 right,1 center"),
            ],
        })),
        ..button("LB_GOODS", [20, 20, 216, ROW * rows as i32], b"")
    };
    let mut buy = button("BTN_BUY", [20, 300, 80, 20], b"Buy");
    buy.own.on_press = Some("@screen:press:3".to_string());
    let mut close = button("BTN_CLOSE", [120, 300, 80, 20], b"Close");
    close.own.on_press = Some("@screen:close".to_string());
    vec![list, buy, close]
}

struct Shop {
    assets: Fake,
    vm: ViewModel,
    stack: Stack,
}

impl Shop {
    fn open(close_on_esc: bool) -> Shop {
        Shop::with(close_on_esc, root(640, 480, market(SHOWN)))
    }

    fn with(close_on_esc: bool, layout: Gui) -> Shop {
        let mut assets = Fake::new();
        assets.layouts.insert(LAYOUT, layout);
        let vm = ViewModel {
            mod_screen: Some(ModScreenView {
                id: "my-mod:market".to_string(),
                title: None,
                close_on_esc,
                is_live: false,
            }),
            ..ViewModel::default()
        };
        let mut stack = Stack::new(crate::screens::open);
        stack.mark_controls();
        stack.open("mod_screen", &vm);
        Shop { assets, vm, stack }
    }

    fn step(&mut self, input: &UiInput) -> Frame {
        self.stack.step(&mut self.assets, &self.vm, input)
    }

    /// The pages that the screen asks for in a frame of `ms` milliseconds.
    fn asked(&mut self, pressed: &[Key], ms: u16) -> Vec<u32> {
        let input = UiInput {
            dt: f32::from(ms) / 1000.0,
            ..keys(pressed)
        };
        let intents = self.step(&input).intents.into_iter();
        intents
            .filter_map(|intent| match intent {
                Intent::Game(GameAction::Screen(ScreenAct::Ask { table, first, rows })) => {
                    (table == "goods" && rows == 20).then_some(first)
                }
                _ => None,
            })
            .collect()
    }

    /// The host sends 20 rows from `first` on.
    fn sent(&mut self, first: usize) {
        let row = |number: usize| TableRow {
            key: number as i64 * 10,
            cells: vec![
                TableCell::Text(format!("ware {number}")),
                TableCell::Number(number as i64),
                TableCell::Decimal(0.5),
            ],
        };
        let rows = (first..first + 20).map(row).collect();
        self.vm
            .tables
            .of("my-mod", "goods")
            .take(first, GOODS, rows);
    }

    /// The words that stand in the rows of the list, with the left edge of each and its width.
    fn words(&mut self) -> Vec<(String, f32, f32)> {
        let frame = self.step(&keys(&[]));
        let marks = frame.layers.iter().flat_map(|layer| &layer.marks);
        let words = marks
            .filter(|mark| mark.tag == "PROTOITEM")
            .flat_map(|mark| &mark.words);
        words
            .map(|words| {
                let text = String::from_utf8_lossy(&words.bytes).into_owned();
                (text, words.rect[0], words.font.measure(&words.bytes))
            })
            .collect()
    }
}

fn asks() -> Result<String, String> {
    let mut shop = Shop::open(true);
    let mut asked: Vec<Vec<u32>> = vec![shop.asked(&[], 16), shop.asked(&[], 16)];
    // A page that does not come is asked for again after a second.
    asked.push(shop.asked(&[], 1_100));
    shop.sent(0);
    asked.push(shop.asked(&[], 16));
    // The end of the table.
    let down = vec![Key::Down; 16];
    asked.push(shop.asked(&down, 16));
    shop.sent(20);
    asked.push(shop.asked(&[], 16));
    let first = shop.words().first().map(|(text, ..)| text.clone());
    // A page without rows says that the table has changed.
    shop.vm
        .tables
        .of("my-mod", "goods")
        .take(0, GOODS, Vec::new());
    asked.push(shop.asked(&[], 16));
    let still = shop.words().first().map(|(text, ..)| text.clone());
    let wanted: [&[u32]; 7] = [&[0], &[], &[0], &[], &[20], &[], &[0, 20]];
    expect(
        &format!("asked {asked:?}, not {wanted:?}; the first row {first:?}, then {still:?}"),
        asked == wanted && first.as_deref() == Some("ware 7") && still == first,
    )
    .map(|()| format!("the pages asked for in seven frames: {asked:?}"))
}

/// How long a frame of a screen takes that shows 50 rows of three columns. The design allows
/// 0.3 ms on its own computer. The check allows four times that, because it also runs on slower
/// computers and beside other programs.
///
/// Other programs only make a frame slower, so the time is that of the fastest round. The rounds end
/// when it is below the limit.
fn time() -> Result<String, String> {
    const ROWS: usize = 50;
    const LIMIT_MS: f64 = 1.2;
    const ROUNDS: usize = 12;
    const LEAST_ROUNDS: usize = 3;
    const FRAMES: usize = 100;
    const PAUSE: Duration = Duration::from_millis(250);
    let mut shop = Shop::with(true, root(640, 1_040, market(ROWS)));
    for first in [0, 20, 40] {
        shop.asked(&[], 16);
        shop.sent(first);
    }
    let words = shop.words().len();
    let mut round = || {
        let mut times = [0.0; FRAMES];
        for time in &mut times {
            let begun = Instant::now();
            std::hint::black_box(shop.step(&keys(&[])));
            *time = begun.elapsed().as_secs_f64() * 1e3;
        }
        times.sort_by(f64::total_cmp);
        times[FRAMES / 2]
    };
    let mut best = round();
    for nth in 1..ROUNDS {
        if nth >= LEAST_ROUNDS && best < LIMIT_MS {
            break;
        }
        std::thread::sleep(PAUSE);
        best = best.min(round());
    }
    expect(
        &format!("{words} words of {ROWS} rows, and a frame takes {best:.3} ms"),
        words == ROWS * 3 && best < LIMIT_MS,
    )
    .map(|()| format!("a frame with {ROWS} rows takes {best:.3} ms, and the design allows 0.3 ms"))
}

fn columns() -> Result<String, String> {
    let mut shop = Shop::open(true);
    shop.asked(&[], 16);
    shop.sent(0);
    let words = shop.words();
    let row: Vec<_> = words.iter().take(3).collect();
    let [
        (name, at, _),
        (price, price_at, price_wide),
        (share, share_at, share_wide),
    ] = row[..]
    else {
        return Err(format!("the first row has no three cells: {words:?}"));
    };
    // The list is 216 wide and its rows end 8 before its edges. The columns have 100, 50 and
    // 50 of the rest, with 6 between two of them.
    let right = price_at + price_wide;
    let middle = share_at + share_wide / 2.0;
    let is_near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    expect(
        &format!("{row:?}, {} words", words.len()),
        (name.as_str(), price.as_str(), share.as_str()) == ("ware 0", "0", "0.5")
            && is_near(*at, 28.0)
            && is_near(right, 28.0 + 100.0 + 44.0)
            && is_near(middle, 28.0 + 150.0 + 22.0)
            && words.len() == 3 * SHOWN,
    )
    .map(|()| format!("{row:?}"))
}

fn acts(frame: Frame) -> Vec<Intent> {
    let is_sound = |intent: &Intent| matches!(intent, Intent::Sound(_));
    let is_ask = |intent: &Intent| {
        matches!(
            intent,
            Intent::Game(GameAction::Screen(ScreenAct::Ask { .. }))
        )
    };
    (frame.intents.into_iter())
        .filter(|intent| !is_sound(intent) && !is_ask(intent))
        .collect()
}

fn presses() -> Result<String, String> {
    let mut shop = Shop::open(true);
    shop.asked(&[], 16);
    // No row has come yet, so the first press speaks of none.
    shop.stack.press("BTN_BUY");
    let early = acts(shop.step(&keys(&[])));
    shop.sent(0);
    let on_row = UiInput {
        // The fourth row, in a window of 800 by 600.
        pointer: Some([80.0 + 60.0, 60.0 + 20.0 + 3.5 * ROW as f32]),
        moved: true,
        click: true,
        ..keys(&[])
    };
    let row = acts(shop.step(&on_row));
    shop.stack.press("BTN_BUY");
    let buy = acts(shop.step(&keys(&[])));
    shop.stack.press("BTN_CLOSE");
    shop.step(&keys(&[]));
    let press = |control: &str, row: Option<i64>, number: i32| {
        [Intent::Game(GameAction::Screen(ScreenAct::Press {
            control: control.to_string(),
            row: row.map(|key| ("goods".to_string(), key)),
            number,
        }))]
    };
    let told = format!("early {early:?}, row {row:?}, buy {buy:?}");
    let is_right = early == press("BTN_BUY", None, 3)
        && row == press("LB_GOODS", Some(30), 0)
        && buy == press("BTN_BUY", Some(30), 3)
        && !shop.stack.is_open();
    expect(&told, is_right).map(|()| told)
}

fn back() -> Result<String, String> {
    let mut open = Shop::open(true);
    open.step(&keys(&[]));
    open.step(&keys(&[Key::Back]));
    let mut held = Shop::open(false);
    held.step(&keys(&[]));
    let said = acts(held.step(&keys(&[Key::Back])));
    let stays = held.stack.is_open();
    // Two seconds later one Back closes nothing, and two do.
    for _ in 0..30 {
        held.asked(&[], 100);
    }
    held.step(&keys(&[Key::Back]));
    let stays_later = held.stack.is_open();
    held.step(&keys(&[Key::Back]));
    let told = format!("said {said:?}, open {stays} and {stays_later}");
    let is_back = matches!(
        &said[..],
        [Intent::Game(GameAction::Screen(ScreenAct::Press { control, .. }))] if control == "back"
    );
    expect(
        &told,
        !open.stack.is_open() && is_back && stays && stays_later && !held.stack.is_open(),
    )
    .map(|()| told)
}

fn files() -> Result<String, String> {
    const RIGHT: &str = r#"
[screen]
id = "my-mod:market"
title = "Market"
cursor = "free_rmb_look"
pause_policy = "none"
close_on_esc = false
open_input = "open_market"

[[control]]
tag = "LB_GOODS"
kind = "list_box"
left = 20
top = 20
width = 200
height = 200
component = "list_table"
options = { table = "goods", columns = [{ width = 2 }, { width = 1.5, align = "right" }] }
"#;
    let tokens = Tokens::read()?;
    let read = |text: &str| screen_files::parse(("my-mod", "market"), "market.toml", text, &tokens);
    let screen = read(RIGHT)?;
    let short = read("[screen]\n")?;
    let is_right = screen.title.as_deref() == Some("Market")
        && screen.owner() == "my-mod"
        && screen.cursor == Cursor::FreeRmbLook
        && screen.pause == Pause::None
        && !screen.close_on_esc
        && screen.open_input.as_deref() == Some("open_market")
        && (short.cursor, short.pause) == (Cursor::Free, Pause::SinglePlayerOnly)
        && short.close_on_esc;
    let change = |from: &str, to: &str| read(&RIGHT.replace(from, to)).err();
    let wrong = [
        change("my-mod:market", "other:market"),
        change("\"none\"", "\"never\""),
        change("title =", "titel ="),
        change("[screen]", "[window]"),
        change("align = \"right\"", "align = \"up\""),
        change("table = \"goods\"", "table = \"the goods\""),
        change("left = 20", "left = 20\non_press = \"@screen:push\""),
    ];
    let presses = ["@screen:press", "@screen:press:3", "@screen:close"].map(|event| {
        let to = format!("left = 20\non_press = \"{event}\"");
        read(&RIGHT.replace("left = 20", &to)).err()
    });
    let faults: Vec<&str> = wrong.iter().flatten().map(String::as_str).collect();
    let names = [
        "ui/screens/market.toml",
        "ui/screens/Market.toml",
        "ui/market.toml",
    ]
    .map(screen_files::name_of_file);
    expect(
        &format!("{screen:?}, {short:?}, {faults:#?}, {names:?}, {presses:?}"),
        is_right
            && presses == [None, None, None]
            && faults.len() == wrong.len()
            && names == [Some("market"), None, None],
    )
    .map(|()| faults.join("; "))
}

/// A screen belongs to its mod when the profile calls the layer of the mod by another name, as
/// the program of a modder does with `mod`. The input of the mod finds it by the id of the mod.
fn layer() -> Result<String, String> {
    let root = std::env::temp_dir().join(format!("kjk-mod-screen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let read = || -> std::io::Result<ModLayer> {
        std::fs::create_dir_all(root.join(screen_files::FOLDER))?;
        std::fs::write(root.join("mod.toml"), "[mod]\nid = \"my-mod\"\n")?;
        let screen = "[screen]\nid = \"my-mod:market\"\nopen_input = \"open_market\"\n";
        std::fs::write(root.join("ui/screens/market.toml"), screen)?;
        Ok(ModLayer::Folder {
            name: "mod".to_string(),
            files: Arc::new(DirIndex::of_mod_folder(&root)?),
        })
    };
    let made = read().map_err(|why| why.to_string());
    let tokens = Tokens::read()?;
    let found = made.map(|layer| {
        let layers = [layer];
        let (screens, faults) = screen_files::of_layers(&layers, &tokens);
        let opened = screen_files::of_mod(&layers, ("my-mod", "market"), &tokens);
        (screens, faults, opened)
    });
    let _ = std::fs::remove_dir_all(&root);
    let (screens, faults, opened) = found?;
    let owners: Vec<&str> = screens.iter().map(|screen| screen.owner()).collect();
    let said = format!(
        "owners {owners:?}, faults {faults:?}, opened {:?}",
        opened.is_ok()
    );
    expect(
        &said,
        owners == ["my-mod"] && faults.is_empty() && opened.is_ok(),
    )
    .map(|()| said)
}

/// The title of the file stands in the label `LBL_TITLE`, also when the label is a copy of one of
/// the game that has other words. A label with words of its own in the file keeps them.
fn title() -> Result<String, String> {
    let tokens = Tokens::read()?;
    let read = |label: &str| {
        let text = format!(
            "[screen]\ntitle = \"Market\"\n[[control]]\ntag = \"LBL_TITLE\"\n\
             part = \"optionsmain:LBL_TITLE\"\n{label}\n"
        );
        let screen = screen_files::parse(("my-mod", "market"), "market.toml", &text, &tokens)?;
        Ok::<_, String>(screen.title)
    };
    let titles = [
        read("")?,
        read("text = \"The shop\"")?,
        read("strref = 1")?,
        read("bind_text = \"mod:my-mod:name\"")?,
    ];
    let copied = button("LBL_TITLE", [20, 0, 200, 20], b"Options");
    let shown = |title: Option<String>| {
        let mut shop = Shop::with(true, root(640, 480, vec![copied.clone()]));
        if let Some(view) = &mut shop.vm.mod_screen {
            view.title = title;
        }
        shop.stack = Stack::new(crate::screens::open);
        shop.stack.open("mod_screen", &shop.vm);
        shop.step(&keys(&[]));
        let words = shop.stack.text_of("LBL_TITLE", &shop.vm);
        words.map(|words| String::from_utf8_lossy(&words).into_owned())
    };
    let shown = titles.clone().map(shown);
    let told = format!("the titles {titles:?} and the words of the label {shown:?}");
    let is_right = titles == [Some("Market".to_string()), None, None, None]
        && shown[0].as_deref() == Some("Market")
        && shown[1].as_deref() != Some("Market");
    expect(&told, is_right).map(|()| told)
}

/// A label that shows a value of the mod is empty until the mod sends the value, also when the
/// label is a copy of one of the game that has other words. A label with words of its own in the
/// file shows those until then.
fn no_value_yet() -> Result<String, String> {
    let tokens = Tokens::read()?;
    let read = |label: &str| {
        let text = format!(
            "[screen]\n[[control]]\ntag = \"LBL_SAID\"\npart = \"optsound:LBL_MUSIC\"\n{label}\n"
        );
        let screen = screen_files::parse(("my-mod", "market"), "market.toml", &text, &tokens)?;
        let (File::Override { controls, .. } | File::Standalone { controls, .. }) = screen.layout;
        Ok::<_, String>(controls.first().and_then(|control| control.words.clone()))
    };
    let words = [
        read("bind_text = \"mod:my-mod:said\"")?,
        read("bind_text = \"mod:my-mod:said\"\ntext = \"Welcome\"")?,
        read("")?,
    ];
    let own = |text: &str| Some(Words::Own(text.to_string()));
    let told = format!("the words of the three labels are {words:?}");
    expect(&told, words == [own(""), own("Welcome"), None]).map(|()| told)
}

/// A long table keeps the rows near the last page. A shorter one drops the rows past its end.
fn tables() -> Result<String, String> {
    let mut vm = ViewModel::default();
    let table = vm.tables.of("my-mod", "goods");
    let page = |first: usize| (first..first + 64).map(|_| TableRow::default()).collect();
    for first in (0..90_000).step_by(64) {
        table.take(first, 100_000, page(first));
    }
    let kept = (0..100_000).filter(|row| table.row(*row).is_some()).count();
    let last = (table.row(89_900).is_some(), table.row(50).is_some());
    table.take(0, 30, page(0));
    let past = (table.row(29).is_some(), table.row(30).is_some());
    let cells = [
        TableCell::Decimal(12.5),
        TableCell::Decimal(3.0),
        TableCell::Decimal(0.126),
        TableCell::Number(-7),
    ];
    let shown = cells.map(|cell| String::from_utf8_lossy(&cell.field().text).into_owned());
    let told = format!("{kept} rows kept, {last:?}, {past:?}, {shown:?}");
    let is_right = kept <= 4_096
        && last == (true, false)
        && past == (true, false)
        && shown == ["12.5", "3", "0.13", "-7"];
    expect(&told, is_right).map(|()| told)
}
