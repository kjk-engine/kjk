//! Checks of the functions of `kjk.view_tables@1`: a WebAssembly module and a script open a
//! screen and fill a table in a running world, and the player has to get the same from both.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sim::Seat;
use sim::WorldConfig;
use sim::action::{Action, ScreenUse};
use sim::combat::Relation;
use sim::inventory::PARTY;
use sim::notice::{ModScreen, Notice, Screen};
use sim::probe::guards::{Post, Stage};
use sim::probe::mod_game::Game;
use sim::probe::{Checks, check};
use sim_core::InternId;
use sim_core::campaign::Owner;
use sim_core::cold_cx::{KvSync, KvValue};
use sim_core::faction::Membership;
use sim_core::screens::{Cell, Page};

use crate::interop_probes::{Modules, SAMPLES, Scratch, Screen as Drawing, opened};

const SUBSCRIBES: &str = r#"
[events.subscribe]
"test.*" = true
"screen.*" = true
"#;

/// The same uses as those of the guest `usher`, as a script.
const SCRIPT: &str = r#"
const GOODS = 30;

fn send(who, first, rows) {
    let end = min(first + rows, GOODS);
    let all = [];
    for row in first..end {
        all.push(#{
            key: row - 5,
            cells: ["Spice", row * 10, 0.5, #{ icon: "ip_spice" }, #{ line: row }, ()],
        });
    }
    send_page(who, #{ table: "goods", first: first, total: GOODS, rows: all });
}

fn on_event(ctx) {
    let who = ctx.actors[0];
    let about = ctx.actors[1];
    switch ctx.topic {
        "test.open" => {
            open_screen(who, "market", about);
            set_screen_value(who, "credits", 250);
            set_screen_value(who, "title", "Market");
            send(who, 0, 3);
            return;
        }
        "screen.page.asked" => send(who, parse_int(ctx.data.first), parse_int(ctx.data.rows)),
        "screen.pressed" => if ctx.data.control == "close" { close_screen(who); },
    }
    let count = 0;
    for viewer in list_viewers("market") {
        if viewer.who == who && viewer.about == about { count += 1; }
    }
    kv_set(ctx.topic, count);
}
"#;

/// What came of the uses of one mod.
struct Used {
    /// What the second player got, and what the first one got.
    told: [Vec<ModScreen>; 2],
    /// How many players had the screen open when each event came.
    viewers: Vec<(&'static str, i64)>,
    /// The rows that the screen asked for came in the same tick, although the party was paused.
    is_paused_page: bool,
    fault: String,
}

fn uses(id: &str, root: PathBuf) -> Result<Used, String> {
    let mods = Arc::new(opened(&[root])?);
    let mut game = Game::with_mods_on(2, mods, |level| level)?;
    let (who, store) = (game.players[1], game.store);
    game.steps(2);
    game.told();
    game.tell("test.open", &[], [Some(who), Some(store)]);
    game.steps(2);
    let act = |used| (1, Action::UseScreen(Box::new(used)));
    let press = |control: &str| {
        act(ScreenUse::Press {
            control: control.to_string(),
            row: None,
            number: 1,
        })
    };
    let mut all = game.told();
    game.step([(0, Action::Break)]);
    game.step([act(ScreenUse::Ask {
        table: "goods".to_string(),
        first: 10,
        rows: 64,
    })]);
    let paused = game.told();
    let is_page =
        |notice: &Notice| matches!(notice, Notice::Show(Screen::OfMod(ModScreen::Page { .. })));
    let is_paused_page =
        game.last.paused_by.is_some() && paused.iter().any(|(_, notice)| is_page(notice));
    all.extend(paused);
    game.step([(0, Action::Resume)]);
    game.steps(2);
    game.step([press("close")]);
    game.steps(3);
    all.extend(game.told());
    let mut told = [Vec::new(), Vec::new()];
    for (seat, notice) in all {
        if let Notice::Show(Screen::OfMod(news)) = notice {
            told[usize::from(seat != Seat(1))].push(news);
        }
    }
    let topics = [
        "screen.opened",
        "screen.page.asked",
        "screen.pressed",
        "screen.closed",
    ];
    let viewers = topics.map(|topic| {
        let kept = (game.world.mod_kv()).get(id, KvSync::AuthorityOnly, topic);
        match kept {
            Some(KvValue::Int(count)) => (topic, *count),
            _ => (topic, -1),
        }
    });
    let costs = game.world.mod_costs();
    let cost = costs.into_iter().find(|cost| cost.mod_id == id);
    let fault = cost.and_then(|cost| cost.events.last_fault);
    Ok(Used {
        told,
        viewers: viewers.to_vec(),
        is_paused_page,
        fault: fault.as_deref().unwrap_or("none").to_string(),
    })
}

/// What the player has to get from the mod `id`: the screen, two values, the first three rows,
/// the rows that the screen asked for, and the end.
fn is_right(used: &Used, id: &str) -> bool {
    let [own, other] = &used.told;
    let of_page = |news: &ModScreen, first: u32, count: u32| {
        let ModScreen::Page { mod_id, page } = news else {
            return false;
        };
        let Some(page) = Page::read(page).filter(|page| page.table == "goods") else {
            return false;
        };
        let rows = page.rows().zip(first..).filter(|(row, number)| {
            let wanted = [
                Cell::Text("Spice"),
                Cell::Number(i64::from(*number) * 10),
                Cell::Decimal(0.5),
                Cell::Icon("ip_spice"),
                Cell::Line(*number),
                Cell::Empty,
            ];
            row.key == i64::from(*number) - 5 && row.cells().eq(wanted)
        });
        let is_all = rows.count() == count as usize && page.rows().count() == count as usize;
        mod_id == id && (page.first, page.total) == (first, 30) && is_all
    };
    let value = |news: &ModScreen, wanted: (&str, KvValue)| {
        matches!(news, ModScreen::Value { mod_id, key, value }
            if mod_id == id && (key.as_str(), value) == (wanted.0, &wanted.1))
    };
    let [open, credits, title, first, second, close] = &own[..] else {
        return false;
    };
    let screen = format!("{id}:market");
    let viewers = used.viewers.iter().map(|(_, count)| *count);
    *open == ModScreen::Open { screen }
        && value(credits, ("credits", KvValue::Int(250)))
        && value(title, ("title", KvValue::Str("Market".to_string())))
        && of_page(first, 0, 3)
        && of_page(second, 10, 20)
        && *close == ModScreen::Close
        && other.is_empty()
        && used.is_paused_page
        && viewers.eq([1, 1, 1, 0])
}

fn said(used: &Used) -> String {
    let [own, other] = &used.told;
    let words = own.iter().map(|news| match news {
        ModScreen::Open { .. } => "a screen".to_string(),
        ModScreen::Close => "its end".to_string(),
        ModScreen::Value { key, .. } => format!("the value {key}"),
        ModScreen::Page { page, .. } => format!("a page of {} bytes", page.len()),
    });
    let words: Vec<String> = words.collect();
    let viewers = used.viewers.iter();
    let viewers: Vec<String> = viewers
        .map(|(topic, count)| format!("{topic} {count}"))
        .collect();
    format!(
        "The player got {}, and the other player got {} messages. The players with the screen at each event were {}. The rows came while the party was paused: {}. The last fault is {}.",
        words.join(", "),
        other.len(),
        viewers.join(", "),
        used.is_paused_page,
        used.fault
    )
}

fn module(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = std::fs::read(&modules.usher)
        .map_err(|why| format!("{}: {why}", modules.usher.display()))?;
    let manifest = format!(
        r#"tier = 1
[requires]
interfaces = ["kjk.store@1", "kjk.interop@1", "kjk.view_tables@1"]
[capabilities]
wasm = true
kv = true
[kv]
max_bytes = 2048
max_keys = 32
all_peers_max_bytes = 256
{SUBSCRIBES}
[wasm]
module = "usher.wasm"
[wasm.hooks]
kjk_on_event = 0
"#
    );
    let root = scratch.with("usher", &manifest, &[("usher.wasm", &bytes)])?;
    let used = uses("usher", root)?;
    Ok((is_right(&used, "usher"), said(&used)))
}

/// A drawing module opens a screen of its mod, fills a table and closes the screen, without the
/// simulation. It sees no screen and no table of another mod.
fn drawing(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    use mod_abi::screens::TableState;
    use wasm_host::{TableWrite, ViewCell, ViewScreenCommand as Command, ViewScreens};

    let bytes = std::fs::read(&modules.painter)
        .map_err(|why| format!("{}: {why}", modules.painter.display()))?;
    let manifest = |interfaces: &str| {
        format!(
            "tier = 1\n[requires]\ninterfaces = [{interfaces}]\n[capabilities]\nui = true\n\
             view_wasm = true\n[view_wasm]\nmodule = \"painter.wasm\"\npriority = 0\n"
        )
    };
    let files: &[(&str, &[u8])] = &[("painter.wasm", &bytes)];
    let silent = scratch.with("silent-painter", &manifest(""), files)?;
    let refused = Drawing::of(&silent).err().unwrap_or_else(String::new);
    let root = scratch.with("painter", &manifest(r#""kjk.view_tables@1""#), files)?;
    let mut module = Drawing::of(&root)?;
    let snapshot = Game::with_mods(1, Arc::new(opened(&[])?))?.last;

    // The screen of another mod is open, and that mod has a table with the same name.
    let state = |chosen_key, rows| TableState {
        chosen_key,
        rows,
        first: 1,
        shown: 2,
        chosen: 1,
    };
    let seen = |open: Option<&str>, tables: &[(&str, TableState)]| ViewScreens {
        open: open.map(str::to_string),
        tables: (tables.iter())
            .map(|(of, state)| ((of.to_string(), "goods".to_string()), *state))
            .collect(),
    };
    let other = ("other-mod", state(9, 90));
    let opens = module.draw_screens(&snapshot, seen(Some("other-mod:market"), &[other]))?;
    let sees_other = module.key("open") != "none";
    let is_open = Some("painter:market");
    let fills = module.draw_screens(&snapshot, seen(is_open, &[other]))?;
    let keys = ["open", "is_known", "done", "refused"];
    let first = keys.map(|key| module.key(key).to_string());
    let own = |chosen_key| [other, ("painter", state(chosen_key, 2))];
    let _ = module.draw_screens(&snapshot, seen(is_open, &own(5)))?;
    let keys = ["is_known", "rows", "first", "shown", "chosen", "chosen_key"];
    let then = keys.map(|key| module.key(key).to_string());
    let closes = module.draw_screens(&snapshot, seen(is_open, &own(-7)))?;

    let table = |write| Command::Table {
        table: "goods".to_string(),
        write,
    };
    let cell = |row, column, cell| table(TableWrite::Cell { row, column, cell });
    let wanted = [
        table(TableWrite::Len(2)),
        table(TableWrite::Key { row: 1, key: -7 }),
        cell(0, 0, ViewCell::Text("Spice".to_string())),
        cell(0, 1, ViewCell::Icon("ip_spice".to_string())),
        cell(0, 2, ViewCell::Number(-4.0)),
        cell(1, 2, ViewCell::Number(2.5)),
        cell(1, 0, ViewCell::Text(String::new())),
    ];
    let is_right = !sees_other
        && opens == [Command::Open("painter:market".to_string())]
        && fills == wanted
        && first == ["market", "0", "7", "10"]
        && then == ["1", "2", "1", "2", "1", "5"]
        && closes == [Command::Close]
        && refused.contains("kjk.view_tables@1");
    Ok((
        is_right,
        format!(
            "The module opened its screen: {opens:?}. It saw the screen of another mod: \
             {sees_other}. It made {} right changes, and {} wrong calls were refused. Then it read \
             {then:?} of its table. The player chose the last row: {closes:?}. A module that does \
             not name the interface: {refused}",
            first[2], first[3]
        ),
    ))
}

fn script(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = |interfaces: &str| {
        format!(
            "[requires]\ninterfaces = [{interfaces}]\n[scripts]\nentry = \"main.rhai\"\n{SUBSCRIBES}"
        )
    };
    let all = manifest(r#""kjk.store@1", "kjk.view_tables@1""#);
    let used = uses("clerk", scratch.script("clerk", &all, SCRIPT)?)?;
    let without = manifest(r#""kjk.store@1""#);
    let fault = uses("silent", scratch.script("silent", &without, SCRIPT)?)?.fault;
    Ok((
        is_right(&used, "clerk") && fault.contains("kjk.view_tables@1"),
        format!(
            "{} A script that does not name the interface gets this fault: {fault}",
            said(&used)
        ),
    ))
}

/// The page of the Market Terminal that a player got last, as texts, and its number of rows in
/// all.
#[derive(Debug, Clone, PartialEq, Default)]
struct Goods {
    total: u32,
    rows: Vec<(i64, Vec<String>)>,
}

/// What the players got since the last call: the values and the last page of each seat.
fn terminal_news(game: &mut Game, seats: usize) -> Vec<(BTreeMap<String, String>, Goods)> {
    let mut all = vec![<(BTreeMap<_, _>, Goods)>::default(); seats];
    for (seat, notice) in game.told() {
        let Notice::Show(Screen::OfMod(news)) = notice else {
            continue;
        };
        let (values, goods) = &mut all[usize::from(seat.0)];
        match news {
            ModScreen::Value { key, value, .. } => {
                let text = match value {
                    KvValue::Str(text) => text,
                    KvValue::Int(number) => number.to_string(),
                    other => format!("{other:?}"),
                };
                values.insert(key, text);
            }
            ModScreen::Page { page, .. } => {
                let Some(page) = Page::read(&page) else {
                    continue;
                };
                let text = |cell: Cell<'_>| match cell {
                    Cell::Text(text) => text.to_string(),
                    Cell::Number(number) => number.to_string(),
                    other => format!("{other:?}"),
                };
                let rows = page.rows();
                *goods = Goods {
                    total: page.total,
                    rows: rows
                        .map(|row| (row.key, row.cells().map(text).collect()))
                        .collect(),
                };
            }
            ModScreen::Open { .. } | ModScreen::Close => {}
        }
    }
    all
}

/// Two players use the Market Terminal of the sample Dynamic Economy at the same time. One of
/// them looks at the medicine and buys a medpac. The other one looks at everything.
fn terminal(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    const MEDPAC: &str = "g_i_medeqpmnt01";
    let root = crate::campaign_probes::economy(scratch, modules)?;
    let mut game = Game::with_mods(2, Arc::new(opened(&[root])?))?;
    // The markets get their stock in the first second.
    game.steps(130);
    game.told();
    let act = |seat: u8, used| (seat, Action::UseScreen(Box::new(used)));
    let opened = || ScreenUse::Opened {
        screen: "dynamic-economy:market_terminal".to_string(),
    };
    let ask = |first| ScreenUse::Ask {
        table: "goods".to_string(),
        first,
        rows: 20,
    };
    let press = |control: &str, number| ScreenUse::Press {
        control: control.to_string(),
        row: None,
        number,
    };
    game.step([act(0, opened()), act(1, opened())]);
    game.step([act(0, ask(0)), act(1, ask(20))]);
    game.steps(2);
    let first = terminal_news(&mut game, 2);
    let is_page = |goods: &Goods, count: usize, total: u32| {
        let is_row = |(_, cells): &(i64, Vec<String>)| cells.len() == 5 && !cells[1].is_empty();
        goods.rows.len() == count && goods.total == total && goods.rows.iter().all(is_row)
    };
    let is_paged = is_page(&first[0].1, 20, 50) && is_page(&first[1].1, 20, 50);
    let is_other_page = first[0].1.rows != first[1].1.rows;

    // The first player chooses the medicine.
    game.step([act(0, press("BTN_GOODS3", 3))]);
    game.steps(2);
    let medicine = terminal_news(&mut game, 2);
    let (values, goods) = &medicine[0];
    let is_medicine = is_page(goods, 10, 10) && goods.rows.iter().all(|row| row.1[2] == "Medicine");
    let is_alone = medicine[1].1 == Goods::default() && medicine[1].0.is_empty();
    let stock_here = |goods: &Goods| {
        let here = goods.rows.iter().find(|row| row.1[0] == ">");
        here.and_then(|row| row.1[3].parse::<i64>().ok())
    };
    let before = stock_here(goods);
    let price = values
        .get("medpac")
        .and_then(|text| text.parse::<i64>().ok());

    // The first player buys a medpac.
    let had = game.money(Owner::Group(0));
    game.step([act(0, press("BTN_MEDPAC", 0))]);
    game.steps(4);
    let bought = terminal_news(&mut game, 2);
    let paid = had - game.money(Owner::Group(0));
    let count = game.count(PARTY, MEDPAC) + game.count(game.players[0].0, MEDPAC);
    let after = stock_here(&bought[0].1);
    let said = bought[0].0.get("said").cloned();
    let is_told = said.as_deref() == Some("You bought a medpac.");
    // The terminal sends the new stock at once, and not only in the next second.
    let is_less = after.is_some() && after < before;
    let is_bought = Some(paid) == price && count == 1 && is_less && is_told;

    // Everybody gets the new stock each second. Then the first player closes the screen.
    game.steps(130);
    let next = terminal_news(&mut game, 2);
    let is_refreshed = is_page(&next[0].1, 10, 10) && is_page(&next[1].1, 50, 50);
    // Without credits the player gets nothing, and the terminal says why.
    let had = game.money(Owner::Group(0));
    game.fund(game.players[0], -had);
    game.step([act(0, press("BTN_MEDPAC", 0))]);
    game.steps(4);
    let poor = terminal_news(&mut game, 2)[0].0.get("said").cloned();
    let is_refused = poor.as_deref() == Some("You have too few credits.")
        && game.count(PARTY, MEDPAC) + game.count(game.players[0].0, MEDPAC) == 1;
    game.step([act(0, ScreenUse::Closed)]);
    game.steps(130);
    let last = terminal_news(&mut game, 2);
    let is_closed = last[0].1 == Goods::default() && is_page(&last[1].1, 50, 50);
    let kept = (game.players.iter()).filter(|player| {
        let key = format!("goods.{}", player.0);
        let kv = game.world.mod_kv();
        kv.get("dynamic-economy", KvSync::AuthorityOnly, &key)
            .is_some()
    });
    let kept = kept.count();
    let costs = game.world.mod_costs();
    let faults: u64 = costs.iter().map(|cost| cost.cost.faults).sum();
    let is_right = is_paged
        && is_other_page
        && is_medicine
        && is_alone
        && is_bought
        && is_refreshed
        && is_refused
        && is_closed
        && (kept, faults) == (0, 0);
    Ok((
        is_right,
        format!(
            "Two players got 20 of 50 rows each: {is_paged}, and different ones: {is_other_page}. The first row is {:?}. The first player chose medicine and got {} rows, and the other one got nothing: {is_alone}. A medpac cost {price:?}, and the player paid {paid} and has {count}. The stock went from {before:?} to {after:?}. The terminal said {said:?}, and to a player without credits {poor:?}. After a second both got new rows: {is_refreshed}. After the first player closed the screen only the other one did: {is_closed}. {kept} choices are still kept and {faults} calls failed.",
            first[0].1.rows.first(),
            goods.rows.len(),
        ),
    ))
}

const LEDGER: &str = "faction-ledger";
const DOCKS: InternId = InternId::of("faction-ledger:faction/dock_guild");
const SMUGGLERS: InternId = InternId::of("faction-ledger:faction/smugglers");

/// A game of `seats` players with the sample Faction Ledger, its built module and its guilds.
/// `posts` says where characters stand who are nobody's enemy.
fn guilds(
    scratch: &Scratch,
    modules: &Modules,
    seats: u8,
    posts: &[Post],
) -> Result<Stage, String> {
    const FILES: [&str; 3] = ["mod.toml", "scripts/ledger.rhai", "records/guilds.rec.toml"];
    let (from, root) = (
        Path::new(SAMPLES).join(LEDGER),
        scratch.folder().join(LEDGER),
    );
    let mut files = FILES.map(|file| (file, from.join(file))).to_vec();
    files.push(("faction_ledger.wasm", modules.guilds.clone()));
    for (file, from) in files {
        let to = root.join(file);
        let folder = to.parent().ok_or("a file has no folder")?;
        std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
        std::fs::copy(&from, &to).map_err(|why| format!("{}: {why}", from.display()))?;
    }
    let records = std::fs::read_to_string(root.join(FILES[2])).map_err(|why| why.to_string())?;
    let records = record::parse_record_toml(&records, FILES[2])?;
    let records = faction_builtin::records()?.with(&[(LEDGER.to_string(), records)])?;
    let catalog =
        faction_builtin::catalog(&records).map_err(|problems| record::list_problems(&problems))?;
    let mods = Arc::new(opened(&[root])?);
    let config = WorldConfig {
        seats,
        ..WorldConfig::one_seat()
    };
    let mut stage = Stage::with_mods(config, mods, posts, |level| {
        level.with_faction_records(Arc::new(catalog))
    })?;
    stage.game.steps(2);
    stage.game.told();
    Ok(stage)
}

/// The calls of mods that failed.
fn faults(game: &Game) -> Vec<String> {
    let costs = game.world.mod_costs();
    let found = costs.iter().map(|cost| cost.events.last_fault.clone());
    found.flatten().collect()
}

/// A player joins the Dock Guild and rises in it. The price of a merchant falls each time, and a
/// smuggler becomes an enemy. Nothing changes for the other player, who joins nobody.
fn membership(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    // The smuggler stands behind the wall in the middle of the ground.
    let post = Post {
        at: [1.0, -3.0],
        ..Post::default()
    };
    let mut stage = guilds(scratch, modules, 2, &[post])?;
    let smuggler = stage.guards[0];
    let game = &mut stage.game;
    let [who, other] = [game.players[0], game.players[1]];
    game.give(game.store.0, "blade", 1, true)?;
    let mut state = game.world.script_state().clone();
    let factions = Arc::make_mut(&mut state.mods.factions);
    let faction = SMUGGLERS;
    (factions.members).insert(smuggler.0, vec![Membership { faction, rank: 0 }]);
    game.world.set_script_state(state);
    let press = |game: &mut Game, control: &str| {
        let used = ScreenUse::Press {
            control: control.to_string(),
            row: None,
            number: 0,
        };
        game.step([(0, Action::UseScreen(Box::new(used)))]);
        game.steps(4);
    };
    let screen = format!("{LEDGER}:ledger");
    let opened = ScreenUse::Opened { screen };
    game.step([(0, Action::UseScreen(Box::new(opened)))]);
    let mut seen = Vec::new();
    for control in ["", "BTN_JOIN", "BTN_RISE"] {
        if control == "BTN_RISE" {
            let store = game.store;
            for _ in 0..5 {
                game.tell("character.died", &[], [Some(store), Some(who)]);
            }
            game.steps(2);
        }
        if !control.is_empty() {
            press(game, control);
        }
        game.open_store(who);
        game.open_store(other);
        // The merchant asks for new prices once a second.
        game.steps(130);
        seen.push([who, other].map(|player| {
            let price = game.last.goods.offer(player.0, true, "blade");
            let relation = game.relation(smuggler, player);
            (price, relation == Some(Relation::Hostile))
        }));
    }
    let usual = seen[0][0].0.ok_or("the merchant has no price")?;
    let less = |percent: u32| Some(usual * (100 - percent) / 100);
    let wanted = [(less(0), false), (less(5), true), (less(10), true)];
    let faults = faults(game);
    let is_right = usual > 20
        && seen.iter().map(|of| of[0]).eq(wanted)
        && seen.iter().all(|of| of[1] == (Some(usual), false))
        && faults.is_empty();
    Ok((
        is_right,
        format!(
            "What a blade costs, and whether the smuggler is an enemy, for the player who joins and for the other one: {seen:?}. Faults: {faults:?}"
        ),
    ))
}

/// Two players use the sample Faction Ledger. One of them joins a guild and rises in rank.
fn ledger(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut game = guilds(scratch, modules, 2, &[])?.game;
    let who = game.players[0];
    let act = |seat: u8, used| (seat, Action::UseScreen(Box::new(used)));
    let ask = |table: &str| ScreenUse::Ask {
        table: table.to_string(),
        first: 0,
        rows: 20,
    };
    let press = |control: &str, row: Option<i64>| ScreenUse::Press {
        control: control.to_string(),
        row: row.map(|key| sim::action::TableRow {
            table: "guilds".to_string(),
            key,
        }),
        number: 0,
    };
    for seat in 0..2 {
        let screen = "faction-ledger:ledger".to_string();
        game.step([act(seat, ScreenUse::Opened { screen })]);
        game.step([act(seat, ask("guilds"))]);
    }
    game.steps(2);
    let first = terminal_news(&mut game, 2);
    let is_listed = first.iter().all(|(_, guilds)| {
        let names = guilds.rows.iter().map(|(_, cells)| cells[0].as_str());
        guilds.total == 3 && names.eq(["Dock Guild", "Smugglers", "Salvagers"])
    });
    // What the terminal says after a press, and what the player sees of the ranks then.
    let mut said = Vec::new();
    let mut ranks = Goods::default();
    let mut presses = |game: &mut Game, control: &str, row: Option<i64>| {
        game.step([act(0, press(control, row))]);
        game.steps(4);
        let news = terminal_news(game, 2).swap_remove(0);
        said.push(news.0.get("said").cloned().unwrap_or_else(String::new));
        if news.1.total > 0 {
            ranks = news.1;
        }
    };
    presses(&mut game, "BTN_RISE", None);
    presses(&mut game, "BTN_JOIN", None);
    presses(&mut game, "BTN_RISE", None);
    presses(&mut game, "LB_GUILDS", Some(1));
    presses(&mut game, "BTN_JOIN", None);
    presses(&mut game, "LB_GUILDS", Some(0));
    // Five kills are enough for the second rank.
    let store = game.store;
    for _ in 0..5 {
        game.tell(
            "character.died",
            &[("tag", "thug")],
            [Some(store), Some(who)],
        );
    }
    game.steps(2);
    presses(&mut game, "BTN_RISE", None);
    let wanted = [
        "You are not a member of this guild.",
        "Welcome to the guild.",
        "You need more fame for this rank.",
        "",
        "This guild does not take members of its enemy.",
        "",
        "You have a new rank.",
    ];
    let state = game.world.script_state();
    let members = &state.mods.factions.members;
    let rank = members.get(&who.0).and_then(|of| {
        let own = of.iter().find(|member| member.faction == DOCKS);
        own.map(|member| member.rank)
    });
    let mark = ranks.rows.iter().find(|(_, cells)| cells[0] == ">");
    let mark = mark.map(|(_, cells)| cells[1].clone());
    let faults = faults(&game);
    let is_right = is_listed
        && said == wanted
        && rank == Some(1)
        && mark.as_deref() == Some("Dock Warden")
        && faults.is_empty();
    Ok((
        is_right,
        format!(
            "Both players see the three guilds: {is_listed}. The ledger said {said:?}. The first player has the rank {rank:?}, and the mark stands beside {mark:?}. Faults: {faults:?}"
        ),
    ))
}

/// A check that needs a folder for its mods. It says whether everything is right and what it saw.
type Uses<'a> = dyn Fn(&Scratch) -> Result<(bool, String), String> + 'a;

/// The checks of the group "mod screens".
pub fn probes(modules: &Modules) -> Checks {
    let of = |uses: &Uses<'_>| {
        let scratch = Scratch::new("screens")?;
        let (is_good, said) = uses(&scratch)?;
        check(is_good, said)
    };
    vec![
        (
            "the screen of a module",
            of(&|scratch| module(scratch, modules)),
        ),
        ("the screen of a script", of(&script)),
        (
            "the screen of a drawing module",
            of(&|scratch| drawing(scratch, modules)),
        ),
        (
            "the Market Terminal of Dynamic Economy",
            of(&|scratch| terminal(scratch, modules)),
        ),
        (
            "the Faction Ledger",
            of(&|scratch| ledger(scratch, modules)),
        ),
        (
            "what a member of a guild gets",
            of(&|scratch| membership(scratch, modules)),
        ),
    ]
}
