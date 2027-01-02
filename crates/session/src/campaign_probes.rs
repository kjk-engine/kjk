//! Checks of what the mods of a profile do with a campaign, in a running world without an
//! installed game: campaign tables, trades, the clock, encounters, systems, prices, and the
//! rules of a session. The native half of the same parts has its checks in `sim_probes::mod_probes`.
//!
//! The mods are folders that the checks write, and the sample Dynamic Economy.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use mod_abi::campaign::FUEL_ROW;
use mod_abi::interop::FUEL_CALL;
use sim::action::Action;
use sim::inventory::PARTY;
use sim::probe::mod_game::Game;
use sim::probe::{Checks, check};
use sim_core::SimId;
use sim_core::campaign::Owner;
use sim_core::cold_cx::{KvSync, KvValue};
use sim_core::events::MOST_FUEL_OF_EVENTS;
use sim_core::systems::MOST_FUEL_OF_TICK;

use crate::interop_probes::{Modules, SAMPLES, Scratch, opened, refusal};

/// The ticks of a second.
const SECOND: u32 = 125;
const MARKETS: &str = "dynamic-economy";

fn game(seats: u8, roots: &[PathBuf]) -> Result<Game, String> {
    Game::with_mods(seats, Arc::new(opened(roots)?))
}

/// Sends an event of the engine with these two actors, and goes on for one tick.
fn tell(game: &mut Game, topic: &str, actors: [Option<SimId>; 2]) {
    game.tell(topic, &[], actors);
}

fn value(game: &Game, of: &str, key: &str) -> Option<KvValue> {
    let kept = game.world.mod_kv().get(of, KvSync::AuthorityOnly, key);
    kept.cloned()
}

fn int(game: &Game, of: &str, key: &str) -> i64 {
    match value(game, of, key) {
        Some(KvValue::Int(value)) => value,
        _ => 0,
    }
}

/// The last thing that went wrong in a mod's code.
fn fault(game: &Game, of: &str) -> String {
    let costs = game.world.mod_costs();
    let cost = costs.into_iter().find(|cost| cost.mod_id == of);
    let fault = cost.and_then(|cost| cost.events.last_fault.or(cost.system.last_fault));
    fault.unwrap_or_else(|| "no fault".to_string())
}

/// The sections that the module `broker` and the script of the same check need.
const SECTIONS: &str = r#"
[events.subscribe]
"test.*" = true
"cost.*" = true
"trade.*" = true
"change.refused" = true
"clock.skipped" = true
[tables.rows]
key = "u64"
value = "fixed:8"
max_rows = 4
[tables.names]
key = "str32"
value = "var:16"
max_rows = 100
[tables.many]
key = "u64"
value = "fixed:16"
max_rows = 64
[encounters.ambush]
creatures = { thug = 3 }
range_m = 6
"#;

fn broker(scratch: &Scratch, modules: &Modules) -> Result<PathBuf, String> {
    let bytes = std::fs::read(&modules.broker)
        .map_err(|why| format!("{}: {why}", modules.broker.display()))?;
    let manifest = format!(
        r#"tier = 1
[requires]
interfaces = ["kjk.store@1", "kjk.interop@1", "kjk.systems@1", "kjk.economy@1", "kjk.world@1"]
[capabilities]
wasm = true
kv = true
[kv]
max_bytes = 2048
max_keys = 32
all_peers_max_bytes = 256
{SECTIONS}
[wasm]
module = "broker.wasm"
[wasm.hooks]
kjk_on_event = 0
kjk_system_tick = 0
kjk_on_time_advance = 0
kjk_price_quote = 0
[wasm.system]
cadence = "hz25"
on_time_advance = true
"#
    );
    scratch.with("broker", &manifest, &[("broker.wasm", &bytes)])
}

/// The same uses as those of the module `broker`, as a script.
const SCRIPT: &str = r#"
fn add(key) {
    let before = kv_get(key);
    kv_set(key, if before == () { 1 } else { before + 1 });
}

fn count(checks) {
    let good = 0;
    for (is_good, nth) in checks {
        if is_good { good += 1; } else { kv_set("wrong", nth + 1); }
    }
    good
}

fn tables() {
    let checks = [];
    checks.push(table_len("rows") == 0);
    for number in [3, 1, 2] { table_set("rows", number, "ship 00" + number); }
    checks.push(table_len("rows") == 3);
    checks.push(table_get("rows", 2) == "ship 002");
    checks.push(table_get("rows", 9) == ());
    let rows = table_scan("rows", 2, 10);
    checks.push(rows.len() == 2 && rows[0].key == 2 && rows[1].value == "ship 003");
    checks.push(table_scan("rows", 0, 1).len() == 1);
    checks.push(table_remove("rows", 1) && !table_remove("rows", 1));
    table_set("names", "corellia", "ship");
    table_set("names", "alderaan", "");
    let names = table_scan("names", "", 10);
    checks.push(names[0].key == "alderaan" && names[1].value == "ship");
    count(checks)
}

fn trades(player, shop) {
    let checks = [];
    checks.push(read_purse("party", "credits") == 1000);
    checks.push(read_purse(player, "credits") == 1000);
    checks.push(read_purse("world", "ore") == 0);
    checks.push(read_item_base_cost("BLADE") == 100 && read_item_base_cost("moon") == ());
    let has = query_inventory("party");
    checks.push(has.len() == 1 && has[0].item == "medpac" && has[0].count == 3);
    let stock = read_store_stock(shop);
    checks.push(stock.len() == 2 && stock[1].item == "gem" && stock[1].endless);
    request_trade(7, player, [
        #{ from: player, to: shop, credits: 150 },
        #{ from: shop, to: player, item: "blade" },
    ]);
    request_trade(8, player, [#{ from: player, credits: 5000 }]);
    request_trade(9, player, [#{ to: "faction:miners", money: 25, currency: "ore" }]);
    adjust_store_stock(shop, "medpac", 5);
    count(checks)
}

fn world(player, shop) {
    let checks = [];
    checks.push(read_campaign_clock() > 0);
    let place = read_current_location(player);
    kv_set("module", place.module_tag);
    checks.push((place.x != 0.0 || place.y != 0.0) && read_current_location(999999) == ());
    checks.push(find_object("Shop") == shop && find_object("shop", 1) == ());
    let stage = read_journal_stage("k_trade");
    checks.push(stage == () || stage == 0);
    checks.push(read_global_var("no_such_name") == ());
    set_journal_stage("K_TRADE", 20);
    spawn_encounter("ambush", player);
    spawn_encounter("nothing", player);
    despawn_mod_entity(player);
    advance_campaign_clock(90);
    count(checks)
}

fn on_event(ctx) {
    switch ctx.topic {
        "test.tables" => kv_set(ctx.topic, tables()),
        "test.economy" => kv_set(ctx.topic, trades(ctx.actors[0], ctx.actors[1])),
        "test.world" => kv_set(ctx.topic, world(ctx.actors[0], ctx.actors[1])),
        "test.full" => { for number in 0..9 { table_set("rows", number, "ship 000"); } },
        "trade.accepted" => add("accepted"),
        "clock.skipped" => add("clocks"),
        "trade.refused" => add(ctx.data.reason),
        "change.refused" => add(ctx.data.reason),
    }
}
"#;

/// Uses all functions with the mod `id`, and gives what came of it.
fn uses(id: &str, root: PathBuf, wanted: [i64; 3]) -> Result<(bool, String), String> {
    let mut game = game(1, &[root])?;
    let (player, store) = (game.players[0], game.store);
    game.give(store.0, "blade", 1, false)?;
    game.give(store.0, "gem", 5, true)?;
    game.give(PARTY, "medpac", 3, false)?;
    // `GetObjectByTag` and the stock know a new thing one tick later.
    game.steps(2);
    for topic in ["test.tables", "test.economy", "test.world"] {
        tell(&mut game, topic, [Some(player), Some(store)]);
    }
    game.steps(5);
    let good = ["test.tables", "test.economy", "test.world"].map(|topic| int(&game, id, topic));
    let answers = ["accepted", "money", "name", "holder", "clocks"].map(|key| int(&game, id, key));
    let state = game.world.script_state();
    let made = state.mods.made.len();
    let (stage, skipped) = (state.quest("k_trade"), state.mods.skipped_ms);
    let miners = Owner::Faction(sim_core::InternId::of("miners"));
    let ore = sim_core::campaign::PurseId {
        owner: miners,
        currency: sim_core::InternId::of("ore"),
    };
    let ore = state.money(ore);
    let (credits, shop) = (
        game.money(Owner::Group(0)),
        game.money(Owner::Holder(store)),
    );
    let has = [
        game.count(PARTY, "blade"),
        game.count(store.0, "blade"),
        game.count(store.0, "medpac"),
    ];
    let module = value(&game, id, "module");
    let wrong = int(&game, id, "wrong");
    let is_right = good == wanted
        && answers == [2, 1, 1, 1, 1]
        && (made, stage, skipped) == (3, 20, 90_000)
        && (credits, shop, ore) == (850, 150, 25)
        && has == [1, 0, 5]
        && module == Some(KvValue::Str(sim::determinism::GROUND.to_string()));
    let said = format!(
        "{good:?} of {wanted:?} uses of the functions gave what they should (the last wrong one is {wrong}). Of the trades and changes {answers:?} were accepted, had too little money, an unknown name, a creature of someone else, and moved the clock. The party has {credits} credits and the store {shop}. A guild has {ore} units of ore. The party has {} blade, and the store {} blades and {} medpacs. {made} creatures came, the quest is at {stage}, and the clock is {skipped} ms ahead. The area is {module:?}. The last fault is {}.",
        has[0],
        has[1],
        has[2],
        fault(&game, id)
    );
    Ok((is_right, said))
}

fn module(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    uses("broker", broker(scratch, modules)?, [16, 8, 5])
}

fn script(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = format!(
        "[requires]\ninterfaces = [\"kjk.store@1\", \"kjk.economy@1\", \"kjk.world@1\"]\n[scripts]\nentry = \"main.rhai\"\n{SECTIONS}"
    );
    let root = scratch.script("clerk", &manifest, SCRIPT)?;
    let (is_right, said) = uses("clerk", root.clone(), [8, 6, 5])?;
    // A table that is full ends the call, and nothing of the call stays.
    let mut game = game(1, &[root])?;
    tell(&mut game, "test.full", [None, None]);
    let rows = game.world.mod_kv().data().tables.named("clerk", "rows");
    let rows = rows.map(sim_core::tables::Table::len);
    let full = fault(&game, "clerk");
    Ok((
        is_right && rows == Some(0) && full.contains("rows"),
        format!("{said} A call that fills a table of 4 rows with 9 leaves {rows:?} rows: {full}"),
    ))
}

fn systems(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let run = |reloads: bool| -> Result<_, String> {
        let mut game = game(1, &[broker(scratch, modules)?])?;
        let player = game.players[0];
        let gem = game.give(game.store.0, "gem", 5, true)?;
        game.give(game.store.0, "blade", 1, false)?;
        game.steps(49);
        if reloads {
            game.reload()?;
        }
        game.steps(50);
        let counted = ["calls", "periods"].map(|key| int(&game, "broker", key));
        let wait = Action::SkipTime { seconds: 3_600 };
        game.step([(0, wait)]);
        game.steps(2);
        let skipped = int(&game, "broker", "skipped");
        game.open_store(player);
        game.steps(2);
        let price = |template| game.last.goods.offer(player.0, true, template);
        let prices = [price("gem"), price("blade")];
        let before = game.money(Owner::Group(0));
        let store = game.store.0;
        game.step([(0, Action::Buy { store, item: gem })]);
        let paid = before - game.money(Owner::Group(0));
        Ok((
            counted,
            skipped,
            prices,
            paid,
            fault(&game, "broker"),
            game.last.authority_hash(),
        ))
    };
    let first = run(false)?;
    let again = run(true)?;
    let (counted, skipped, prices, paid, fault, _) = &first;
    Ok((
        *counted == [58, 20]
            && *skipped == 3_600
            && *prices == [Some(132), Some(110)]
            && *paid == 132
            && first == again,
        format!(
            "In 100 ticks the system ran {} times for {} periods. It heard of {skipped} skipped seconds. A gem and a blade cost {prices:?}, and the player paid {paid}. {fault}. The same after a save: {}",
            counted[0],
            counted[1],
            first == again
        ),
    ))
}

/// The folder of the sample Dynamic Economy, with its built module.
pub(crate) fn economy(scratch: &Scratch, modules: &Modules) -> Result<PathBuf, String> {
    let read =
        |path: &Path| std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()));
    let manifest = read(&Path::new(SAMPLES).join(MARKETS).join("mod.toml"))?;
    let module = read(&modules.economy)?;
    let folder = scratch.folder().join(MARKETS);
    std::fs::create_dir_all(&folder).map_err(|why| why.to_string())?;
    for (name, bytes) in [("mod.toml", manifest), ("dynamic_economy.wasm", module)] {
        std::fs::write(folder.join(name), bytes).map_err(|why| why.to_string())?;
    }
    Ok(folder)
}

/// The stock of the kinds of goods in each of the 20 places, in percent of the usual stock.
fn stocks(game: &Game) -> Vec<Vec<u32>> {
    let table = game.world.mod_kv().data().tables.named(MARKETS, "markets");
    let rows = table.into_iter().flat_map(|table| table.from(&[]));
    let percent = |bytes: &[u8; 4]| u32::from_le_bytes(*bytes) / 10_000;
    rows.map(|(_, value)| value.as_chunks().0.iter().map(percent).collect())
        .collect()
}

fn markets(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let root = economy(scratch, modules)?;
    let mut plain = game(1, &[])?;
    let run = |reloads: bool| -> Result<_, String> {
        let mut game = game(1, std::slice::from_ref(&root))?;
        let (player, store) = (game.players[0], game.store.0);
        let blade = game.give(store, "blade", 1, true)?;
        // Prices are asked for only while a store is open.
        let bytes = game.bytes_for_others();
        let mut told = Vec::new();
        let mut paid = Vec::new();
        for nth in 0..3 {
            game.steps(20 * SECOND);
            let away = stocks(&game);
            game.open_store(player);
            game.steps(2);
            let price = (game.last.goods.offer(player.0, true, "blade")).ok_or("no price")?;
            let before = game.money(Owner::Group(0));
            game.step([(0, Action::Buy { store, item: blade })]);
            paid.push((price, before - game.money(Owner::Group(0))));
            game.step([(0, Action::Leave(store))]);
            told.push(away);
            if reloads && nth == 0 {
                game.reload()?;
            }
            if nth == 1 {
                let seconds = 6 * 3_600;
                game.step([(0, Action::SkipTime { seconds })]);
            }
        }
        let cost = (game.world.mod_costs().into_iter())
            .find(|cost| cost.mod_id == MARKETS)
            .ok_or("the mod is not counted")?;
        let state = (bytes, cost.cost.faults, cost.system.late);
        Ok((told, paid, state, game.last.authority_hash()))
    };
    let first = run(false)?;
    let again = run(true)?;
    let (told, paid, (bytes, faults, late), hash) = &first;
    plain.give(plain.store.0, "blade", 1, true)?;
    let without = plain.bytes_for_others();
    let changed = |from: &Vec<Vec<u32>>, to: &Vec<Vec<u32>>| {
        let pairs = from.iter().flatten().zip(to.iter().flatten());
        pairs.filter(|(a, b)| a != b).count()
    };
    let changes = [changed(&told[0], &told[1]), changed(&told[1], &told[2])];
    let prices: Vec<u32> = paid.iter().map(|(price, _)| *price).collect();
    let is_paid = (paid.iter()).all(|(price, paid)| i64::from(*price) == *paid);
    Ok((
        told[0].len() == 20
            && changes[0] > 20
            && changes[1] > 90
            && is_paid
            && prices.windows(2).any(|pair| pair[0] != pair[1])
            && first == again
            && *bytes == without
            && (*faults, *late) == (0, 0),
        format!(
            "20 places have a market ({}). In 20 seconds {} of 100 stocks changed, and in 6 skipped hours {}. A blade cost {prices:?}, and the player paid that: {is_paid}. The other players receive {bytes} bytes, and {without} without the mod. {faults} calls failed and {late} periods were late. A run with a loaded game ends with the same hash: {} ({hash}).",
            told[0].len() == 20,
            changes[0],
            changes[1],
            first == again
        ),
    ))
}

/// Asks the service of Dynamic Economy for a price, with the question that the event has.
const ASKS: &str = r#"
fn on_event(ctx) {
    let percent = service_call("economy.market@1", "quote", ctx.data.about);
    kv_set("percent", parse_int(percent));
}
"#;

/// Another mod asks the markets for a price, and ships that dock or are destroyed change it.
fn market_service(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let manifest = "[requires]\ninterfaces = [\"kjk.store@1\", \"kjk.interop@1\", \"economy.market@1\"]\n[events.subscribe]\n\"test.ask\" = {}\n[scripts]\nentry = \"main.rhai\"\n";
    let asks = scratch.script("asker", manifest, ASKS)?;
    let mut game = game(1, &[economy(scratch, modules)?, asks])?;
    game.steps(2 * SECOND);
    let (player, area) = (game.players[0], game.world.level().name().to_string());
    let ask = |game: &mut Game| {
        let about = format!("{area} g_i_belt001");
        game.tell("test.ask", &[("about", &about)], [None, None]);
        int(game, "asker", "percent")
    };
    let usual = ask(&mut game);
    for _ in 0..4 {
        tell(&mut game, "space.dock.granted", [Some(player), None]);
    }
    let docked = ask(&mut game);
    for _ in 0..8 {
        tell(&mut game, "vehicle.destroyed", [Some(player), None]);
    }
    let destroyed = ask(&mut game);
    let faults = [fault(&game, "asker"), fault(&game, MARKETS)];
    Ok((
        (50..=200).contains(&usual)
            && docked < usual
            && destroyed > usual
            && faults == ["no fault"; 2],
        format!(
            "A belt costs {usual} percent of its usual price, {docked} percent after 4 ships docked there, and {destroyed} percent after 8 were destroyed. The two mods had {faults:?}."
        ),
    ))
}

/// What `kjk mod check` says about a system that works well, about one that needs three of its
/// four calls, and about a script that works until its limit when it hears an event.
fn trials(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let tried = |root: PathBuf| crate::mod_campaign::tried(&Arc::new(opened(&[root])?));
    let good = tried(economy(scratch, modules)?)?;
    let busy = tried(broker(scratch, modules)?)?;
    let calls = |root: PathBuf| crate::mod_trials::calls_tried(&Arc::new(opened(&[root])?));
    let light = calls(economy(scratch, modules)?)?;
    let manifest = "[events.subscribe]\n\"barter.*\" = true\n[scripts]\nentry = \"main.rhai\"\n";
    let script = scratch.script("toiler", manifest, "fn on_event(ctx) { loop { } }")?;
    let heavy = calls(script)?;
    let is_right = good.is_empty()
        && busy.len() == 1
        && busy[0].contains("needs 3 calls")
        && light.is_empty()
        && heavy.len() == 1
        && heavy[0].starts_with("toiler: one call of `the script` used");
    Ok((
        is_right,
        format!(
            "Dynamic Economy: {good:?} and {light:?}. The test module: {busy:?}. A script without an end: {heavy:?}"
        ),
    ))
}

/// The same shop with one purse for all players and with one for each.
fn purses(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let sample = economy(scratch, modules)?;
    let project = scratch.with(
        "own-purses",
        "[session.belongs_to]\ncredits = \"character\"\n",
        &[],
    )?;
    let run = |roots: &[PathBuf]| -> Result<_, String> {
        let mut game = game(6, roots)?;
        let store = game.store.0;
        let blade = game.give(store, "blade", 1, true)?;
        for player in game.players.clone() {
            game.fund(player, 100);
        }
        game.steps(1);
        let start = [0, 1, 5].map(|seat| game.credits(seat));
        let mut paid = Vec::new();
        for nth in 0..6 {
            let player = game.players[usize::from(nth)];
            game.open_store(player);
            game.steps(2);
            let price = (game.last.goods.offer(player.0, true, "blade")).ok_or("no price")?;
            let before = game.credits(nth);
            game.step([(nth, Action::Buy { store, item: blade })]);
            paid.push((i64::from(price), i64::from(before - game.credits(nth))));
            game.step([(nth, Action::Leave(store))]);
        }
        let credits = [0, 1, 2, 3, 4, 5].map(|seat| game.credits(seat));
        Ok((start, paid, credits, game.count(PARTY, "blade")))
    };
    let (start, shared, one, blades) = run(std::slice::from_ref(&sample))?;
    let (own_start, own, six, own_blades) = run(&[sample, project])?;
    let bought = |paid: &[(i64, i64)]| paid.iter().filter(|(price, paid)| price == paid).count();
    Ok((
        start == [1_600; 3]
            && bought(&shared) == 6
            && one.windows(2).all(|pair| pair[0] == pair[1])
            && blades == 6
            && own_start == [1_100, 100, 100]
            && bought(&own) == 1
            && six[1..] == [100; 5]
            && own_blades == 1,
        format!(
            "One purse has {start:?} credits. Each player bought a blade (the price and what was paid): {shared:?}. Then they have {one:?} and {blades} blades. Of six purses with {own_start:?} credits only the first one can pay for a blade: {own:?}. Then they have {six:?} and {own_blades} blade."
        ),
    ))
}

/// A script that makes two groups out of three players and then reads what each of them can use.
/// It writes the credits and the gems of the three players down, and then those of the group 2,
/// of the party and of the world.
const GROUPS: &str = r#"
fn gems(owner) {
    let sum = 0;
    for entry in query_inventory(owner) {
        if entry.item == "gem" { sum += entry.count; }
    }
    sum
}

fn on_event(ctx) {
    if ctx.topic == "test.split" {
        set_group(ctx.actors[0], 2);
        set_group(ctx.actors[1], 2);
        return;
    }
    if ctx.topic == "test.pay" {
        request_trade(1, ctx.actors[0], [
            #{ to: ctx.actors[0], credits: 300 },
            #{ to: ctx.actors[0], item: "gem", count: 2 },
        ]);
        return;
    }
    let text = "";
    for owner in [ctx.actors[0], ctx.actors[1], "group:2", "party", "world"] {
        text += read_purse(owner, "credits") + " " + gems(owner) + ", ";
    }
    kv_set("seen", text);
}
"#;

/// The three words of `[session.belongs_to]` for credits and items, with a script that makes a
/// group. The two players of the group get 300 credits and 2 gems, and the party has 1,000
/// credits and one gem.
fn owners(scratch: &Scratch) -> Result<(bool, String), String> {
    let mut lines = Vec::new();
    let mut is_right = true;
    // The two players, the group 2, the party and the world, each with credits and gems.
    let cases = [
        ("group", "300 2, 300 2, 300 2, 1000 1, 0 0, "),
        // The first player had the things of the party. The group has a purse beside them.
        ("character", "300 2, 0 0, 0 0, 0 0, 0 0, "),
        ("world", "1300 3, 1300 3, 0 0, 1300 3, 1300 3, "),
    ];
    for (word, wanted) in cases {
        let manifest = format!(
            "[requires]\ninterfaces = [\"kjk.faction@1\", \"kjk.economy@1\"]\n[scripts]\nentry = \"main.rhai\"\n[session.belongs_to]\ncredits = \"{word}\"\nitems = \"{word}\"\nexperience = \"{word}\"\n[events.subscribe]\n\"test.*\" = true\n"
        );
        let id = format!("owners-{word}");
        let root = scratch.script(&id, &manifest, GROUPS)?;
        let mut game = game(3, std::slice::from_ref(&root))?;
        let pack = game.world.script_state().pack_of(game.players[0].0);
        game.give(pack, "gem", 1, false)?;
        game.steps(2);
        let who = [Some(game.players[1]), Some(game.players[2])];
        for topic in ["test.split", "test.pay", "test.look"] {
            tell(&mut game, topic, who);
            game.steps(3);
        }
        let seen = match value(&game, &id, "seen") {
            Some(KvValue::Str(text)) => text,
            _ => fault(&game, &id),
        };
        let shown = [0, 1, 2].map(|seat| game.credits(seat));
        let screens = match word {
            "group" => [1_000, 300, 300],
            "character" => [1_000, 300, 0],
            _ => [1_300; 3],
        };
        is_right &= seen == wanted && shown == screens;
        lines.push(format!("{word}: {seen}the screens show {shown:?}"));
    }
    Ok((is_right, lines.join(". ")))
}

/// Wrong manifests, each with a word that the message has to contain.
fn manifests(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let script = "[scripts]\nentry = \"main.rhai\"\n";
    let wrong = [
        (
            "[tables.a]\nkey = \"text\"\nvalue = \"fixed:4\"\nmax_rows = 1\n",
            "str32",
        ),
        (
            "[tables.a]\nkey = \"u64\"\nvalue = \"fixed:2000\"\nmax_rows = 1\n",
            "1024",
        ),
        (
            "[tables.a]\nkey = \"u64\"\nvalue = \"fixed:4\"\n",
            "max_rows",
        ),
        (
            "[tables.A]\nkey = \"u64\"\nvalue = \"fixed:4\"\nmax_rows = 1\n",
            "small letters",
        ),
        (
            "[tables.big]\nkey = \"str64\"\nvalue = \"var:1024\"\nmax_rows = 4000\n",
            "4352000",
        ),
        ("[encounters.a]\ncreatures = { thug = 33 }\n", "thug"),
        ("[encounters.a]\nrange_m = 5\n", "creatures"),
        ("[session]\nclock = \"slow\"\n", "\"agreed\" or \"fixed\""),
        ("[session.belongs_to]\ncredits = \"faction\"\n", "\"world\""),
        (
            "[session.belongs_to]\nquests = \"character\"\n",
            "\"world\"",
        ),
        (
            "[wasm]\nmodule = \"a.wasm\"\n[wasm.system]\ncadence = \"hz7\"\n[wasm.hooks]\nkjk_price_quote = 0\n",
            "hz25",
        ),
        (
            "[wasm]\nmodule = \"a.wasm\"\n[wasm.system]\ncadence = \"hz5\"\n[wasm.hooks]\nkjk_price_quote = 0\n",
            "kjk_system_tick",
        ),
        (
            "[wasm]\nmodule = \"a.wasm\"\n[wasm.hooks]\nkjk_system_tick = 0\n",
            "[wasm.system]",
        ),
    ];
    let mut said = Vec::new();
    for (nth, (sections, word)) in wrong.into_iter().enumerate() {
        let id = format!("wrong-{nth}");
        let has_module = sections.contains("[wasm]");
        let manifest = match has_module {
            true => format!("tier = 1\n[capabilities]\nwasm = true\n{sections}"),
            false => format!("{script}{sections}"),
        };
        let folder = match has_module {
            true => scratch.with(&id, &manifest, &[])?,
            false => scratch.script(&id, &manifest, "fn on_event(ctx) {}")?,
        };
        let why = refusal(&[folder])?;
        if !why.contains(word) {
            return Err(format!("{sections:?} is refused without {word:?}: {why}"));
        }
        said.push(why);
    }
    // A project and another one.
    let project = |id: &str| scratch.with(id, "[session]\nclock = \"fixed\"\n", &[]);
    let two = refusal(&[project("one")?, project("two")?])?;
    // Nine mods with tables of 4 MB each.
    let table = "[tables.big]\nkey = \"u64\"\nvalue = \"fixed:1016\"\nmax_rows = 4096\n";
    let full = (0..9)
        .map(|nth| {
            let manifest = format!("tier = 2\n[capabilities]\nscripts = true\n{script}{table}");
            let files: &[(&str, &[u8])] = &[("main.rhai", b"fn on_event(ctx) {}")];
            scratch.with(&format!("full-{nth}"), &manifest, files)
        })
        .collect::<Result<Vec<_>, _>>()?;
    opened(&full[..8])?;
    let full = refusal(&full)?;
    // A module that uses a hook without the capability.
    let bytes = std::fs::read(&modules.broker).map_err(|why| why.to_string())?;
    let manifest = "tier = 1\n[requires]\ninterfaces = [\"kjk.store@1\", \"kjk.interop@1\", \"kjk.world@1\"]\n[capabilities]\nwasm = true\nkv = true\n[wasm]\nmodule = \"broker.wasm\"\n[wasm.hooks]\nkjk_on_event = 0\n[events.subscribe]\n\"test.*\" = true\n";
    let silent = refusal(&[scratch.with("silent", manifest, &[("broker.wasm", &bytes)])?])?;
    Ok((
        two.contains("one")
            && two.contains("two")
            && full.contains("33554432")
            && silent.contains("kjk.systems@1")
            && silent.contains("kjk.economy@1"),
        format!(
            "{} wrong manifests are refused, for example: {} | Two projects: {two} | Nine large mods: {full} | A module without its capabilities: {silent}",
            said.len(),
            said[4]
        ),
    ))
}

/// What the module `broker` has used so far.
fn spent(game: &Game) -> sim_core::costs::Cost {
    let costs = game.world.mod_costs();
    let own = costs.into_iter().find(|cost| cost.mod_id == "broker");
    own.map(|own| own.cost).unwrap_or_else(Default::default)
}

/// A module reads 64 rows thirty times and names a place outside of its memory for them. The host
/// has read the rows by then, so the module pays for all of them.
fn rows_without_room(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    const ROWS: u64 = 30 * 64;
    let mut game = game(1, &[broker(scratch, modules)?])?;
    let actors = [Some(game.players[0]), Some(game.store)];
    tell(&mut game, "test.fill", [None, None]);
    // The mod's own system runs too, but not in every tick.
    let mut fuel_of = |topic: &str| {
        let mut tries = (0..10).map(|_| {
            let before = spent(&game);
            tell(&mut game, topic, actors);
            spent(&game).since(before)
        });
        let alone = tries.find(|cost| cost.calls == 1);
        alone.map_or(0, |cost| cost.fuel)
    };
    let (nothing, lost) = (fuel_of("cost.none"), fuel_of("cost.nowhere"));
    let fault = fault(&game, "broker");
    Ok((
        lost >= nothing + ROWS * FUEL_ROW && fault == "no fault",
        format!(
            "{ROWS} rows cost {lost} fuel, and a call that does nothing costs {nothing}. The last fault: {fault}"
        ),
    ))
}

/// What a scan of 64 rows costs a WASM module, for a person to read. The design allows 20 µs.
pub fn cost_of_scan(modules: &Modules) -> Result<String, String> {
    let scratch = Scratch::new("scan")?;
    let mut game = game(1, &[broker(&scratch, modules)?])?;
    tell(&mut game, "test.fill", [None, None]);
    let mut times = Vec::new();
    for _ in 0..200 {
        let mut timed = |topic: &str| {
            let started = Instant::now();
            tell(&mut game, topic, [None, None]);
            started.elapsed().as_secs_f64() * 1e6
        };
        let without = timed("test.none");
        times.push((timed("test.scan") - without) / 20.0);
    }
    times.sort_by(f64::total_cmp);
    let rows = int(&game, "broker", "test.scan");
    Ok(format!(
        "one scan of 64 rows takes {:.2} µs in the middle case and {:.2} µs in the slowest of 100 ({rows} rows read, {})",
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        fault(&game, "broker")
    ))
}

/// The kinds of work whose costs the module `broker` measures, and the topic of each.
const WORK: [(&str, &str); 11] = [
    ("a call that does nothing", "cost.none"),
    ("a loop", "cost.loop"),
    ("scans of 64 rows", "cost.scan"),
    ("reads of a row", "cost.get"),
    ("changes of a row", "cost.set"),
    ("reads of a stored value", "cost.read"),
    ("changes of a stored value", "cost.write"),
    ("reads of a purse", "cost.money"),
    ("reads of a store's stock", "cost.stock"),
    ("reads of a place", "cost.place"),
    ("requests for goods", "cost.restock"),
];

/// How much time a unit of fuel takes for each kind of work, and what that means for a tick in
/// which the systems use all of their fuel (experiment E11). It is for the person who sets the
/// numbers `FUEL_*`, so it is no check.
pub fn cost_of_fuel(modules: &Modules) -> Result<String, String> {
    let scratch = Scratch::new("fuel")?;
    let mut game = game(1, &[broker(&scratch, modules)?])?;
    let actors = [Some(game.players[0]), Some(game.store)];
    tell(&mut game, "test.fill", [None, None]);
    let mut lines = Vec::new();
    for (name, topic) in WORK {
        // The mod's own system runs too. A tick without the event says what it costs.
        let mut times = Vec::new();
        let mut fuel = 0;
        for _ in 0..200 {
            let before = spent(&game);
            tell(&mut game, topic, actors);
            let cost = spent(&game).since(before);
            if cost.calls == 1 {
                times.push(cost.nanos);
                fuel = cost.fuel;
            }
        }
        times.sort_unstable();
        let middle = times.get(times.len() / 2).copied().unwrap_or(0) as f64;
        // The call itself counts too.
        let fuel = fuel + FUEL_CALL;
        let each = middle / fuel as f64;
        lines.push(format!(
            "{name}: {fuel} fuel in {:.1} µs, {each:.3} ns for a unit, {:.2} ms for a full tick",
            middle / 1e3,
            each * MOST_FUEL_OF_TICK as f64 / 1e6
        ));
    }
    lines.push(fault(&game, "broker"));
    lines.extend(cost_of_scripts()?);
    lines.push(cost_of_markets(modules)?);
    Ok(lines.join("\n  "))
}

/// What the Dynamic Economy uses in two minutes in which a store is open.
pub(crate) fn markets_run(modules: &Modules) -> Result<sim::events::ModCost, String> {
    let scratch = Scratch::new("markets")?;
    let mut game = game(1, &[economy(&scratch, modules)?])?;
    game.open_store(game.players[0]);
    game.steps(120 * SECOND);
    let mut costs = game.world.mod_costs().into_iter();
    let own = costs.find(|cost| cost.mod_id == MARKETS);
    own.ok_or_else(|| "the mod has no costs".to_string())
}

/// What a call of the Dynamic Economy takes.
fn cost_of_markets(modules: &Modules) -> Result<String, String> {
    let own = markets_run(modules)?;
    Ok(crate::interop_probes::cost_of_call(&own, false))
}

/// The same for a script. Its units are those of the limit for the events of a tick.
fn cost_of_scripts() -> Result<Vec<String>, String> {
    const SCRIPT: &str = r#"
fn on_event(ctx) {
    if ctx.topic == "cost.loop" {
        let sum = 0;
        for nth in 0..2000 { sum += nth; }
    }
    if ctx.topic == "cost.read" {
        for nth in 0..200 { kv_get("sum"); }
    }
}
"#;
    let scratch = Scratch::new("ops")?;
    let manifest = "[scripts]\nentry = \"main.rhai\"\n[events.subscribe]\n\"cost.*\" = true\n";
    let root = scratch.script("counter", manifest, SCRIPT)?;
    let mut game = game(1, &[root])?;
    let mut lines = Vec::new();
    for (name, topic) in [
        ("a script that does nothing", "cost.none"),
        ("a script with a loop", "cost.loop"),
        ("a script that reads values", "cost.read"),
    ] {
        let mut times = Vec::new();
        let mut fuel = 0;
        for _ in 0..200 {
            let spent = |game: &Game| {
                let costs = game.world.mod_costs();
                costs
                    .into_iter()
                    .map(|cost| cost.cost)
                    .next()
                    .unwrap_or_else(Default::default)
            };
            let before = spent(&game);
            tell(&mut game, topic, [None, None]);
            let cost = spent(&game).since(before);
            times.push(cost.nanos);
            fuel = cost.fuel;
        }
        times.sort_unstable();
        let ops = fuel / script_host::limits::TIER2_OP_FUEL_WEIGHT;
        let counted = script_host::limits::CALL_COST + ops * script_host::limits::OP_COST;
        let middle = times[times.len() / 2] as f64;
        let each = middle / counted as f64;
        lines.push(format!(
            "{name}: {ops} operations in {:.1} µs, which count {counted}, {each:.3} ns for a unit, {:.2} ms for a full tick",
            middle / 1e3,
            each * MOST_FUEL_OF_EVENTS as f64 / 1e6
        ));
    }
    lines.push(fault(&game, "counter"));
    Ok(lines)
}

/// The checks of the group "mod campaigns".
pub fn probes(modules: &Modules) -> Checks {
    let mut checks = Checks::new();
    #[allow(clippy::type_complexity)]
    let mut run = |name: &'static str, of: &dyn Fn(&Scratch) -> Result<(bool, String), String>| {
        let result = Scratch::new("campaign")
            .and_then(|scratch| of(&scratch))
            .and_then(|(is_good, said)| check(is_good, said));
        checks.push((name, result));
    };
    run("what a module does with a campaign", &|scratch| {
        module(scratch, modules)
    });
    run("what a script does with a campaign", &script);
    run("a module's system and prices", &|scratch| {
        systems(scratch, modules)
    });
    run("the markets of Dynamic Economy", &|scratch| {
        markets(scratch, modules)
    });
    run("the price service of Dynamic Economy", &|scratch| {
        market_service(scratch, modules)
    });
    run("systems that `kjk mod check` tries", &|scratch| {
        trials(scratch, modules)
    });
    run("one shop with one purse and with six", &|scratch| {
        purses(scratch, modules)
    });
    run("whom credits and items belong to", &owners);
    run("rows that a module has no room for", &|scratch| {
        rows_without_room(scratch, modules)
    });
    run("wrong manifests", &|scratch| manifests(scratch, modules));
    checks
}
