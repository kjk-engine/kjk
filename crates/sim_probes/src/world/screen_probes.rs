//! Checks of the screens of mods on the host (`kjk.view_tables@1`): who has one open, what a mod
//! hears of it, and what it sends there. The mod here is native code.

use script_ncs::catalog::Catalog;
use script_ncs::vm::ObjectId;
use sim_core::SimId;
use sim_core::campaign::{Request, SessionRules};
use sim_core::cold_cx::KvValue;
use sim_core::screens::{Cell, MOST_PAGE_BYTES, Page, PageWriter, ScreenRequest};

use crate::WorldConfig;
use crate::action::{Action, ScreenUse, TableRow};
use crate::notice::{ModScreen, Notice, Screen};
use crate::probe::mod_game::{Game, MOD};
use crate::probe::{Checks, check, library};
use crate::script::Pending;
use crate::script::mods::ModCampaign;
use crate::wire::{Reader, Writer};

pub fn probes() -> Checks {
    vec![
        ("a mod opens and closes a screen", opened()),
        ("a player opens a screen", opened_by_the_player()),
        ("a script of the game opens a screen", opened_by_a_script()),
        ("a screen asks for rows", pages()),
        ("a player uses a screen", pressed()),
        ("limits of screens", limits()),
        ("screens that do not open", refused()),
        ("a player with a screen leaves", left()),
        ("a screen during a break", during_a_break()),
        ("a load closes the screens", loaded()),
        ("pages of tables", formats()),
    ]
}

fn game(seats: u8) -> Result<Game, String> {
    let config = WorldConfig {
        seats,
        ..WorldConfig::one_seat()
    };
    let mut game = Game::asking(config, SessionRules::default(), |level| level)?;
    game.told();
    Ok(game)
}

fn name(screen: &str) -> String {
    format!("{MOD}:{screen}")
}

/// The mod asks for this, and the host carries it out.
fn ask(game: &mut Game, request: ScreenRequest) {
    game.ask(Request::Screen(request));
    game.step([]);
}

fn open(who: SimId, about: Option<SimId>) -> ScreenRequest {
    ScreenRequest::Open {
        who,
        screen: name("market"),
        about,
    }
}

fn uses(seat: u8, used: ScreenUse) -> (u8, Action) {
    (seat, Action::UseScreen(Box::new(used)))
}

/// What the players see on screens of mods since the last call.
fn seen(game: &mut Game) -> Vec<(u8, ModScreen)> {
    let told = game.told().into_iter();
    told.filter_map(|(seat, notice)| match notice {
        Notice::Show(Screen::OfMod(news)) => Some((seat.0, news)),
        _ => None,
    })
    .collect()
}

/// The events of screens that the mod heard since the last call.
fn heard(game: &Game) -> Vec<(String, String)> {
    let mut heard = game.heard();
    heard.retain(|(topic, _)| topic.starts_with("screen.") || topic == "change.refused");
    heard
}

fn event(topic: &str, facts: &str) -> (String, String) {
    let screen = format!("mod={MOD} screen=market");
    let facts = match facts {
        "" => screen,
        facts => format!("{screen} {facts}"),
    };
    (format!("screen.{topic}"), facts)
}

/// A page of the table `goods` with `rows` rows from `first` on. Each row has the name of a good
/// and its price.
fn page(first: u32, rows: u32, text: &str) -> Box<[u8]> {
    let mut room = [0; MOST_PAGE_BYTES];
    let mut page = PageWriter::new(&mut room, "goods", first, 40).expect("the page has room");
    for row in first..first + rows {
        let cells = [Cell::Text(text), Cell::Number(i64::from(row) * 10)];
        assert!(page.row(i64::from(row), &cells), "the row {row} fits");
    }
    page.finish().into()
}

fn opened() -> Result<String, String> {
    let mut game = game(2)?;
    let [first, second] = [game.players[0], game.players[1]];
    let store = game.store;
    ask(&mut game, open(second, Some(store)));
    let shown = seen(&mut game);
    let opens = ModScreen::Open {
        screen: name("market"),
    };
    let kept = game.world.script_state().mods.screens.clone();
    game.step([]);
    let news = heard(&game);
    ask(&mut game, ScreenRequest::Close { who: first });
    let of_the_other = seen(&mut game);
    ask(&mut game, ScreenRequest::Close { who: second });
    let closed = seen(&mut game);
    game.step([]);
    let end = heard(&game);
    let rest = game.world.script_state().mods.screens.len();
    check(
        shown == [(1, opens)]
            && kept.get(&1).is_some_and(|open| open.about == Some(store))
            && news == [event("opened", "")]
            && of_the_other.is_empty()
            && closed == [(1, ModScreen::Close)]
            && end == [event("closed", "")]
            && rest == 0,
        format!("shown {shown:?}, heard {news:?}, then {closed:?} and {end:?}, {rest} left"),
    )
}

fn opened_by_the_player() -> Result<String, String> {
    let mut game = game(1)?;
    let screen = name("market");
    let begins = ScreenUse::Opened { screen };
    game.step([uses(0, begins.clone())]);
    let first = heard(&game);
    // The same screen again takes the place of the first one.
    game.step([uses(0, begins)]);
    let second = heard(&game);
    let seen = seen(&mut game);
    game.step([uses(0, ScreenUse::Closed)]);
    game.step([uses(0, ScreenUse::Closed)]);
    let last = heard(&game);
    check(
        first == [event("opened", "")]
            && second == [event("closed", ""), event("opened", "")]
            && seen.is_empty()
            && last == [event("closed", "")],
        format!("heard {first:?}, {second:?} and {last:?}, told {seen:?}"),
    )
}

/// The script of a computer opens the screen of a mod for the player who uses it, as the script of
/// a line in a conversation can do too. The mod learns which computer it was.
fn opened_by_a_script() -> Result<String, String> {
    const GAME: &str = "// 0\nobject GetFirstPC();\n";
    const SCRIPTS: [(&str, &str); 4] = [
        (
            "opens",
            "OpenModScreen(GetFirstPC(), \"probe.trader:market\");",
        ),
        ("closes", "CloseModScreen(GetFirstPC());"),
        ("no_mod", "OpenModScreen(GetFirstPC(), \"nobody:market\");"),
        ("no_name", "OpenModScreen(GetFirstPC(), \"market\");"),
    ];
    let catalog = Catalog::parse(GAME).map_err(|why| why.to_string())?;
    let mut scripts = Vec::new();
    for (name, body) in SCRIPTS {
        let source = format!("#include \"kjk_vehicles\"\nvoid main() {{ {body} }}\n");
        let ncs = script_ncs::compile::compile(name, source.as_bytes(), &|_| None, &catalog);
        scripts.push((name, ncs.map_err(|why| why.to_string())?));
    }
    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let mut game = Game::asking(config, SessionRules::default(), |level| {
        level.with_scripts(library(GAME, scripts))
    })?;
    game.told();
    let store = game.store;
    let mut runs = |script: &str| {
        let mut state = game.world.script_state().clone();
        let pending = Pending::new(script, ObjectId(store.0));
        state.pending.push_back(pending);
        game.world.set_script_state(state);
        // The script runs, the host does what it asked for, and the mod hears of it.
        for _ in 0..3 {
            game.step([]);
        }
        let open = game.world.script_state().mods.screens.get(&0).cloned();
        (seen(&mut game), heard(&game), open)
    };
    let (shown, news, open) = runs("opens");
    let (closed, end, rest) = runs("closes");
    let wrong = [runs("no_mod"), runs("no_name")];
    let screen = name("market");
    let is_nothing = |(seen, heard, open): &(Vec<_>, Vec<_>, Option<_>)| {
        seen.is_empty() && heard.is_empty() && open.is_none()
    };
    let lines = game.world.script_report().trace_lines();
    let lines: Vec<&String> = (lines.iter())
        .filter(|line| line.contains("screen for") || line.contains("OpenModScreen:"))
        .collect();
    let faults = &game.world.script_report().faults;
    check(
        shown == [(0, ModScreen::Open { screen })]
            && news == [event("opened", "")]
            && open.is_some_and(|open| open.about == Some(store))
            && closed == [(0, ModScreen::Close)]
            && end == [event("closed", "")]
            && rest.is_none()
            && wrong.iter().all(is_nothing)
            && lines.len() == 2
            && faults.is_empty(),
        format!(
            "shown {shown:?}, heard {news:?}, then {closed:?} and {end:?}. The log says {lines:?} about two wrong names. Faults: {faults:?}"
        ),
    )
}

fn pages() -> Result<String, String> {
    let mut game = game(2)?;
    let who = game.players[1];
    let asks = |first| {
        let table = "goods".to_string();
        uses(
            1,
            ScreenUse::Ask {
                table,
                first,
                rows: 20,
            },
        )
    };
    let send = |page| ScreenRequest::Page { who, page };
    // Without an open screen nobody hears a question, and no page arrives.
    game.step([asks(0)]);
    ask(&mut game, send(page(0, 2, "spice")));
    let before = (heard(&game).len(), seen(&mut game).len());
    ask(&mut game, open(who, None));
    game.step([asks(20)]);
    game.step([]);
    let news = heard(&game);
    seen(&mut game);
    ask(&mut game, send(page(20, 20, "spice")));
    let shown = seen(&mut game);
    let rows = shown.iter().filter_map(|(seat, news)| match news {
        ModScreen::Page { mod_id, page } if *seat == 1 && mod_id == MOD => {
            let page = Page::read(page)?;
            Some((page.table, page.first, page.total, page.rows().count()))
        }
        _ => None,
    });
    let rows: Vec<_> = rows.collect();
    let value = ScreenRequest::Value {
        who,
        key: "credits".to_string(),
        value: KvValue::Int(250),
    };
    ask(&mut game, value);
    let values = seen(&mut game);
    let of_value = values.iter().any(|(seat, news)| {
        let is_right = |key: &str, value: &KvValue| key == "credits" && *value == KvValue::Int(250);
        matches!(news, ModScreen::Value { key, value, .. } if *seat == 1 && is_right(key, value))
    });
    game.step([uses(1, ScreenUse::Closed)]);
    ask(&mut game, send(page(0, 2, "spice")));
    let after = seen(&mut game).len();
    let wanted = event("page.asked", "table=goods first=20 rows=20");
    check(
        before == (0, 0)
            && news == [event("opened", ""), wanted]
            && rows == [("goods", 20, 40, 20)]
            && of_value
            && after == 0,
        format!(
            "without a screen {before:?}, heard {news:?}, got {rows:?}, the value {of_value}, \
             after the end {after}"
        ),
    )
}

fn pressed() -> Result<String, String> {
    let mut game = game(1)?;
    let who = game.players[0];
    ask(&mut game, open(who, None));
    let row = TableRow {
        table: "goods".to_string(),
        key: -7,
    };
    let press = |control: &str, row| {
        let control = control.to_string();
        uses(
            0,
            ScreenUse::Press {
                control,
                row,
                number: 3,
            },
        )
    };
    game.step([]);
    game.heard();
    game.step([
        press("buy", Some(row)),
        press("back", None),
        press("a b", None),
    ]);
    let news = heard(&game);
    let wanted = [
        event("pressed", "control=buy number=3 table=goods key=-7"),
        event("pressed", "control=back number=3"),
    ];
    check(news == wanted, format!("heard {news:?}"))
}

fn limits() -> Result<String, String> {
    let mut game = game(1)?;
    let who = game.players[0];
    ask(&mut game, open(who, None));
    game.step([]);
    seen(&mut game);
    game.heard();
    let text = "x".repeat(110);
    for _ in 0..6 {
        let page = page(0, 60, &text);
        game.ask(Request::Screen(ScreenRequest::Page { who, page }));
    }
    game.step([]);
    let sent = seen(&mut game).len();
    game.step([]);
    let refusals = heard(&game);
    let full = format!("mod={MOD} change=screen request=page reason=full");
    let is_full = |(topic, facts): &(String, String)| topic == "change.refused" && *facts == full;
    // The next tick has room again.
    let page = page(0, 60, &text);
    ask(&mut game, ScreenRequest::Page { who, page });
    let later = seen(&mut game).len();
    let press = || {
        let control = "buy".to_string();
        uses(
            0,
            ScreenUse::Press {
                control,
                row: None,
                number: 0,
            },
        )
    };
    game.step([(); 30].map(|()| press()));
    let pressed = heard(&game).len();
    check(
        (4..6).contains(&sent)
            && refusals.len() == 6 - sent
            && refusals.iter().all(is_full)
            && later == 1
            && pressed == 16,
        format!(
            "{sent} of 6 large pages were sent in one tick and {later} in the next one. \
             The mod heard {refusals:?}. It heard {pressed} of 30 presses"
        ),
    )
}

fn refused() -> Result<String, String> {
    let mut game = game(1)?;
    let (who, store) = (game.players[0], game.store);
    ask(&mut game, open(store, None));
    let screen = "nobody:market".to_string();
    let other = ScreenRequest::Open {
        who,
        screen: screen.clone(),
        about: None,
    };
    ask(&mut game, other);
    game.step([uses(0, ScreenUse::Opened { screen })]);
    let (news, shown) = (heard(&game), seen(&mut game));
    let refused = |reason: &str| {
        let facts = format!("mod={MOD} change=screen request=open reason={reason}");
        ("change.refused".to_string(), facts)
    };
    let kept = game.world.script_state().mods.screens.len();
    check(
        news == [refused("player"), refused("name")] && shown.is_empty() && kept == 0,
        format!("heard {news:?}, shown {shown:?}, {kept} open"),
    )
}

/// The host forgets a screen when nobody has the seat of its player any more. A save keeps the
/// screens that are open.
fn left() -> Result<String, String> {
    let mut game = game(1)?;
    let who = game.players[0];
    ask(&mut game, open(who, None));
    let mut state = game.world.script_state().clone();
    let open = state
        .mods
        .screens
        .get(&0)
        .cloned()
        .ok_or("nothing is open")?;
    state.mods.screens.insert(5, open);
    let mut out = Writer::default();
    state.mods.encode(&mut out);
    let mut input = Reader::new("campaign of mods", &out.0);
    let read = ModCampaign::decode(&mut input).map_err(|error| error.to_string())?;
    let is_kept = read.screens == state.mods.screens;
    game.world.set_script_state(state);
    game.step([]);
    let seats: Vec<u8> = (game.world.script_state().mods.screens.keys())
        .copied()
        .collect();
    check(
        is_kept && seats == [0],
        format!("a save keeps both: {is_kept}. Then the seats {seats:?} have a screen"),
    )
}

fn formats() -> Result<String, String> {
    let cells = [
        Cell::Text("Spice"),
        Cell::Number(-4),
        Cell::Decimal(2.5),
        Cell::Icon("ip_spice"),
        Cell::Line(1_234),
        Cell::Empty,
    ];
    let mut room = [0; MOST_PAGE_BYTES];
    let mut page = PageWriter::new(&mut room, "goods", 3, 5).ok_or("no page")?;
    let long = "x".repeat(200);
    let done = [
        page.row(9, &cells),
        page.row(10, &[Cell::Text(&long)]),
        page.row(i64::MIN, &[]),
    ];
    let bytes = page.finish().to_vec();
    let read = Page::read(&bytes).ok_or("the page cannot be read")?;
    let rows: Vec<(i64, Vec<Cell<'_>>)> = (read.rows())
        .map(|row| (row.key, row.cells().collect()))
        .collect();
    let is_right = rows == [(9, cells.to_vec()), (i64::MIN, Vec::new())];
    // A page that was cut, or that has more bytes than its rows, is none.
    let cut = (0..bytes.len())
        .filter(|len| Page::read(&bytes[..*len]).is_some())
        .count();
    let longer = Page::read(&[&*bytes, &[0]].concat()).is_some();
    let past_the_end = PageWriter::new(&mut [0; 64], "goods", 6, 5).is_some();
    let wrong_name = PageWriter::new(&mut [0; 64], "all goods", 0, 5).is_some();
    let notice = Screen::OfMod(ModScreen::Page {
        mod_id: MOD.to_string(),
        page: bytes.clone().into(),
    });
    let travels = Screen::from_bytes(&notice.to_bytes()).is_ok_and(|read| read == notice);
    check(
        done == [true, false, true]
            && is_right
            && cut == 0
            && !longer
            && !past_the_end
            && !wrong_name
            && travels,
        format!(
            "rows {done:?}, read {rows:?}, {cut} cut pages, longer {longer}, past the end \
             {past_the_end}, a wrong name {wrong_name}, sent {travels}"
        ),
    )
}

/// While the party is paused, a mod still hears what a player does on its screen. No time passes in
/// that step.
fn during_a_break() -> Result<String, String> {
    let mut game = game(1)?;
    let who = game.players[0];
    ask(&mut game, open(who, None));
    game.step([]);
    game.step([(0, Action::Break)]);
    heard(&game);
    let before = game.last.time_ms;
    game.steps(3);
    let asks = ScreenUse::Ask {
        table: "goods".into(),
        first: 20,
        rows: 20,
    };
    game.step([uses(0, asks)]);
    let news = heard(&game);
    let after = game.last.time_ms;
    let is_paused = game.last.paused_by.is_some();
    let wanted = event("page.asked", "table=goods first=20 rows=20");
    check(
        news == [wanted] && before == after && is_paused,
        format!("heard {news:?}, {before} ms before and {after} ms after, paused: {is_paused}"),
    )
}

/// A save can hold open screens. After a load no player sees one, so the host forgets them.
fn loaded() -> Result<String, String> {
    let mut game = game(1)?;
    let who = game.players[0];
    ask(&mut game, open(who, None));
    let before = game.world.script_state().mods.screens.len();
    game.world.after_save_load();
    let after = game.world.script_state().mods.screens.len();
    check(
        before == 1 && after == 0,
        format!("{before} open before the load and {after} after it"),
    )
}
