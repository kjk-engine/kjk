//! A guest that uses every function of campaign tables, `kjk.economy@1`, `kjk.world@1` and
//! `kjk.systems@1`, for the checks of the session layer (`session::campaign_probes`).
//!
//! `kjk_on_event` hears `test.tables`, `test.economy` and `test.world`. Each counts the uses
//! that gave what they should, and keeps the number under the name of the test. The first actor
//! of the event is the player and the second one is a store. The other hooks keep how often
//! they ran.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::campaign::{
    CREDITS, Good, ItemRow, Leg, Name, Owner, economy, name_number, prices, table, work, world,
};
use mod_abi::interop::{Event, SCOPE_HOST, Value, fact, method, store};
use mod_abi::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_INVALID_PTR, SIM_ERR_LIMIT};

#[link(wasm_import_module = "kjk_store_v1")]
unsafe extern "C" {
    fn table_scan(
        table: u32,
        start: *const u8,
        start_len: u32,
        out: *mut u8,
        cap: u32,
        max_rows: u32,
    ) -> i32;
}

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// `[tables.rows]`: the keys are numbers, and a value has 8 bytes. It has room for 4 rows.
const ROWS: u32 = method("rows");
/// `[tables.names]`: the keys are texts, and a value has at most 16 bytes.
const NAMES: u32 = method("names");
/// `[tables.many]`: 64 rows with 16 bytes each, for the measurement of a scan.
const MANY: u32 = method("many");

/// Counts the uses that gave what they should. The first one that did not is kept as `wrong`.
struct Count {
    all: i64,
    good: i64,
}

impl Count {
    fn check(&mut self, is_good: bool) -> Result<(), i32> {
        self.all += 1;
        if is_good {
            self.good += 1;
            return Ok(());
        }
        store::set(SCOPE_HOST, "wrong", Value::Int(self.all))
    }
}

fn key(number: u64) -> [u8; 8] {
    number.to_be_bytes()
}

fn tables(count: &mut Count) -> Result<(), i32> {
    let mut out = [0; 256];
    count.check(table::len(ROWS)? == 0)?;
    for number in [3, 1, 2] {
        table::set(ROWS, &key(number), &(number * 10).to_le_bytes())?;
    }
    count.check(table::len(ROWS)? == 3)?;
    let length = table::get(ROWS, &key(2), &mut out)?;
    count.check(length == Some(8) && out[..8] == 20_u64.to_le_bytes())?;
    count.check(table::get(ROWS, &key(9), &mut out)?.is_none())?;
    count.check(table::get(ROWS, &key(2), &mut out[..4]) == Err(SIM_ERR_LIMIT))?;
    let numbers = table::scan(ROWS, &key(2), &mut out, 10)?;
    let sum = numbers.fold(0, |sum, (key, value)| {
        sum * 1000 + u64::from(key[7]) * 100 + u64::from(value[0])
    });
    count.check(sum == 220_330)?;
    count.check(table::scan(ROWS, &[], &mut out, 1)?.count() == 1)?;
    count.check(table::scan(ROWS, &[], &mut out[..30], 10)?.count() == 1)?;
    let short = table::scan(ROWS, &[], &mut out[..10], 10).map(|rows| rows.count());
    count.check(short == Err(SIM_ERR_LIMIT))?;
    count.check(table::remove(ROWS, &key(1))? && !table::remove(ROWS, &key(1))?)?;
    count.check(table::set(ROWS, &key(1), &[1, 2, 3]) == Err(SIM_ERR_INVALID_CMD))?;
    count.check(table::set(ROWS, b"abc", &[0; 8]) == Err(SIM_ERR_INVALID_CMD))?;
    table::set(ROWS, &key(4), &[0; 8])?;
    table::set(ROWS, &key(5), &[0; 8])?;
    count.check(table::set(ROWS, &key(6), &[0; 8]) == Err(SIM_ERR_LIMIT))?;
    table::set(NAMES, b"corellia", b"ship")?;
    table::set(NAMES, b"alderaan", b"")?;
    let mut names = table::scan(NAMES, b"", &mut out, 10)?;
    count.check(names.next() == Some((b"alderaan", b"")))?;
    count.check(names.next() == Some((b"corellia", b"ship")))?;
    count.check(table::len(method("none")) == Err(SIM_ERR_INVALID_CMD))
}

fn part(from: Option<Owner>, to: Option<Owner>, good: Good) -> Leg {
    Leg { from, to, good }
}

fn trades(count: &mut Count, player: u32, shop: u32) -> Result<(), i32> {
    let (buyer, seller) = (Some(Owner::Holder(player)), Some(Owner::Holder(shop)));
    let name = |text| Name::new(text).unwrap_or(Name::EMPTY);
    count.check(economy::money(Owner::PARTY, CREDITS)? == 1_000)?;
    count.check(economy::money(Owner::Holder(player), CREDITS)? == 1_000)?;
    count.check(economy::money(Owner::World, name_number("ore"))? == 0)?;
    count.check(economy::cost("BLADE")? == Some(100) && economy::cost("moon")?.is_none())?;
    let mut rows = [ItemRow::EMPTY; 4];
    let has = economy::items(Owner::PARTY, 0, &mut rows)?;
    count.check(has == 1 && rows[0].template == name("medpac") && rows[0].count == 3)?;
    let has = economy::stock(shop, 0, &mut rows)?;
    let endless = [rows[0].flags, rows[1].flags];
    count.check(has == 2 && rows[1].template == name("gem") && endless == [0, 1])?;
    count.check(economy::stock(shop, 1, &mut rows)? == 1)?;
    let credits = |amount| Good::Money {
        currency: CREDITS,
        amount,
    };
    let items = |template, count| Good::Items {
        template: name(template),
        count,
    };
    let bought = [
        part(buyer, seller, credits(150)),
        part(seller, buyer, items("blade", 1)),
    ];
    economy::trade(7, player, &bought)?;
    economy::trade(8, player, &[part(buyer, None, credits(5_000))])?;
    let ore = Good::Money {
        currency: name_number("ore"),
        amount: 25,
    };
    let guild = Owner::Faction(name_number("miners"));
    economy::trade(9, player, &[part(None, Some(guild), ore)])?;
    let many = [part(None, buyer, credits(1)); 17];
    count.check(economy::trade(10, player, &many) == Err(SIM_ERR_INVALID_CMD))?;
    economy::restock(shop, "medpac", 5)
}

fn worlds(count: &mut Count, player: u32, shop: u32) -> Result<(), i32> {
    let mut buffer = store::EMPTY;
    count.check(world::clock()? > 0)?;
    let place = world::place(player)?.unwrap_or(mod_abi::campaign::Place::NOWHERE);
    store::set(SCOPE_HOST, "module", Value::Text(place.module.as_str()))?;
    count.check(place.at_m != [0.0; 3] && world::place(999_999)?.is_none())?;
    count.check(world::find("Shop", 0)? == Some(shop) && world::find("shop", 1)?.is_none())?;
    count.check(world::quest("k_trade")?.unwrap_or(0) == 0)?;
    count.check(world::global("no_such_name", &mut buffer)?.is_none())?;
    world::set_quest("K_TRADE", 20)?;
    world::encounter("ambush", player)?;
    world::encounter("nothing", player)?;
    world::despawn(player)?;
    world::skip_time(90)
}

/// Does one kind of work again and again, for the measurement of what a unit of fuel costs.
fn costs(kind: &str, player: u32, shop: u32) -> Result<(), i32> {
    let mut out = [0; 64 * 28];
    match kind {
        "loop" => {
            let mut sum = 1_u32;
            for number in 0..20_000 {
                sum = core::hint::black_box(sum.wrapping_mul(31) ^ number);
            }
            store::set(SCOPE_HOST, "sum", Value::Int(i64::from(sum)))?;
        }
        "scan" => {
            for _ in 0..30 {
                table::scan(MANY, &[], &mut out, 64)?.count();
            }
        }
        // The same scans with a place for the rows that is outside of the memory.
        "nowhere" => {
            for _ in 0..30 {
                let start = [0; 8];
                let out = u32::MAX as *mut u8;
                // SAFETY: the host defines the import with this signature, and it refuses to write
                // outside of the memory.
                let status = unsafe { table_scan(MANY, start.as_ptr(), 8, out, 4_096, 64) };
                if status != SIM_ERR_INVALID_PTR {
                    return Err(status);
                }
            }
        }
        "get" => {
            for number in 0..500 {
                table::get(MANY, &key(number % 64), &mut out)?;
            }
        }
        "set" => {
            for number in 0..300 {
                table::set(MANY, &key(number % 64), &[number as u8; 16])?;
            }
        }
        "read" => {
            let mut buffer = store::EMPTY;
            for _ in 0..500 {
                store::get(SCOPE_HOST, "sum", &mut buffer)?;
            }
        }
        "write" => {
            for number in 0..300 {
                store::set(SCOPE_HOST, "sum", Value::Int(number))?;
            }
        }
        "money" => {
            for _ in 0..500 {
                economy::money(Owner::Holder(player), CREDITS)?;
            }
        }
        "stock" => {
            let mut rows = [ItemRow::EMPTY; 4];
            for _ in 0..500 {
                economy::stock(shop, 0, &mut rows)?;
            }
        }
        "place" => {
            for _ in 0..500 {
                world::place(player)?;
            }
        }
        "restock" => {
            for _ in 0..60 {
                economy::restock(shop, "gem", 0)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Adds one to the number under `key`.
fn add(key: &str, number: i64) -> Result<(), i32> {
    let mut buffer = store::EMPTY;
    let before = store::get(SCOPE_HOST, key, &mut buffer)?;
    let before = before.and_then(Value::int).unwrap_or(0);
    store::set(SCOPE_HOST, key, Value::Int(before + number))
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let mut count = Count { all: 0, good: 0 };
    let (player, shop) = match event.actors() {
        [Some(player), Some(shop)] => (player, shop),
        _ => (0, 0),
    };
    match event.topic {
        "test.tables" => tables(&mut count)?,
        "test.economy" => trades(&mut count, player, shop)?,
        "test.world" => worlds(&mut count, player, shop)?,
        "test.fill" => {
            for number in 0..64 {
                table::set(MANY, &key(number), &[number as u8; 16])?;
            }
        }
        // Reads all 64 rows twenty times.
        "test.scan" => {
            let mut out = [0; 64 * 28];
            for _ in 0..20 {
                count.good += table::scan(MANY, &[], &mut out, 64)?.count() as i64;
            }
        }
        topic if topic.starts_with("cost.") => return costs(&topic[5..], player, shop),
        "trade.accepted" => return add("accepted", 1),
        "trade.refused" | "change.refused" => {
            let reason = fact(event.payload, "reason").unwrap_or("none");
            return add(reason, 1);
        }
        "clock.skipped" => return add("clocks", 1),
        _ => return Ok(()),
    }
    store::set(SCOPE_HOST, event.topic, Value::Int(count.good))
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => -100,
    }
}

/// Counts its calls. The work of one period needs three.
///
/// # Safety
/// The host calls it with its input and with room for the cursor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_system_tick(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let work = unsafe { work(input, output) };
    let at = work.at();
    let kept = add("calls", 1).and_then(|()| add("periods", i64::from(at == 0)));
    match kept {
        Err(error) => error,
        Ok(()) if at < 2 => work.go_on(at + 1),
        Ok(()) => work.done(),
    }
}

/// Counts the seconds that were skipped.
///
/// # Safety
/// The host calls it with its input and with room for the cursor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_time_advance(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let work = unsafe { work(input, output) };
    match add("skipped", i64::from(work.ctx.skipped_s)) {
        Err(error) => error,
        Ok(()) => work.done(),
    }
}

/// A gem costs three times as much, and everything else what it did.
///
/// # Safety
/// The host calls it with the prices and with room for the new ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_price_quote(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let prices = unsafe { prices(input, output) };
    prices.answer(|row| match row.template.as_str() {
        "gem" => row.price * 3,
        _ => row.price,
    })
}
