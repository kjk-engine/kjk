//! Dynamic Economy: the prices of merchants follow the stock of 20 places.
//!
//! - `kjk_system_tick` moves all markets on by one second, once a second.
//! - `kjk_on_time_advance` catches up when the campaign's clock goes forward. Each call works
//!   on a part of the time and says that there is more to do.
//! - `kjk_price_quote` changes the prices that a merchant asks for and pays.
//! - `kjk_on_event` counts what the player bought and sold, and the ships that dock or are
//!   destroyed. It answers the screen "Market Terminal" (`terminal`).
//! - `kjk_service_call` tells other mods the prices (`economy.market@1`).
//!
//! The stock of the places is in the campaign table `markets`, which is a part of the save.

#![no_std]

mod market;
mod terminal;

use market::{
    CARGO, HALF_LIFE_S, Market, NEWS_S, ONE_ITEM, OTHER, PLACES, ROW, good_of, news, place_of,
};
use mod_abi::campaign::{prices, table, work, world};
use mod_abi::interop::{Event, fact, method, question, store};
use mod_abi::wasm::{RPC_ERR_INVALID_BUFFER, RPC_ERR_UNKNOWN_METHOD};

mod_abi::export_io_buffer!();
mod_abi::export_service_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The table `[tables.markets]` of `mod.toml`.
const MARKETS: u32 = method("markets");
/// The bytes of a row in a scan: the lengths, the key and the value.
const SCANNED: usize = mod_abi::campaign::ROW_HEAD + 8 + ROW;
/// The half-lives that one call of `kjk_on_time_advance` works on.
const STEPS_OF_CALL: u32 = 2;
/// After this many half-lives nothing is left of the old stock.
const MOST_STEPS: u32 = 64;

fn market(place: usize) -> Result<Market, i32> {
    let mut row = [0; ROW];
    let found = table::get(MARKETS, &(place as u64).to_be_bytes(), &mut row)?;
    Ok(found.map_or(Market::USUAL, |_| Market::read(&row)))
}

fn keep(place: usize, market: &Market) -> Result<(), i32> {
    table::set(MARKETS, &(place as u64).to_be_bytes(), &market.write())
}

/// All markets. A game that has none yet gets them with a random stock.
fn markets() -> Result<[Market; PLACES], i32> {
    let mut markets = [Market::USUAL; PLACES];
    if table::len(MARKETS)? == 0 {
        for market in &mut markets {
            *market = Market::opening(store::random()?);
        }
        return Ok(markets);
    }
    let mut bytes = [0; PLACES * SCANNED];
    for (key, value) in table::scan(MARKETS, &[], &mut bytes, PLACES)? {
        let place = key.last().copied().map_or(0, usize::from);
        if let (Some(market), Ok(row)) = (markets.get_mut(place), value.try_into()) {
            *market = Market::read(row);
        }
    }
    Ok(markets)
}

fn keep_all(markets: &[Market; PLACES]) -> Result<(), i32> {
    (markets.iter().enumerate()).try_for_each(|(place, market)| keep(place, market))
}

fn happens(markets: &mut [Market; PLACES]) -> Result<(), i32> {
    let (place, good, change) = news(store::random()?);
    markets[place].change(good, change);
    Ok(())
}

fn second() -> Result<(), i32> {
    let mut markets = markets()?;
    markets.iter_mut().for_each(|market| market.recover(1));
    if store::random()? % NEWS_S == 0 {
        happens(&mut markets)?;
    }
    keep_all(&markets)?;
    terminal::refresh(&markets)
}

/// Moves the markets on once a second.
///
/// # Safety
/// The host calls it with its input and with room for the cursor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_system_tick(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let work = unsafe { work(input, output) };
    match second() {
        Ok(()) => work.done(),
        Err(error) => error,
    }
}

/// Works on the half-lives from `from` on, and on the rest of the time at the end. Gives where
/// the next call goes on.
fn catch_up(skipped_s: u32, from: u32) -> Result<Option<u32>, i32> {
    let steps = (skipped_s / HALF_LIFE_S).min(MOST_STEPS);
    let mut markets = markets()?;
    let to = steps.min(from + STEPS_OF_CALL);
    for _ in from..to {
        (markets.iter_mut()).for_each(|market| market.recover(HALF_LIFE_S));
        for _ in 0..HALF_LIFE_S / NEWS_S {
            happens(&mut markets)?;
        }
    }
    if to == steps {
        let rest = skipped_s % HALF_LIFE_S;
        markets.iter_mut().for_each(|market| market.recover(rest));
    }
    keep_all(&markets)?;
    Ok((to < steps).then_some(to))
}

/// Catches up after the campaign's clock went forward.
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
    match catch_up(work.ctx.skipped_s, work.at() as u32) {
        Ok(None) => work.done(),
        Ok(Some(from)) => work.go_on(from.into()),
        Err(error) => error,
    }
}

/// The market where a character is.
fn place_near(who: u32) -> Result<Option<usize>, i32> {
    let place = world::place(who)?;
    Ok(place.map(|place| place_of(place.module.as_str())))
}

/// Changes the prices of a merchant. It gets them after the markup of the store and after the
/// mods before this one.
///
/// # Safety
/// The host calls it with the prices and with room for the new ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_price_quote(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let prices = unsafe { prices(input, output) };
    let market = match place_near(prices.ctx.trader) {
        Ok(place) => place.map_or(Ok(Market::USUAL), market),
        Err(error) => Err(error),
    };
    match market {
        Ok(market) => prices.answer(|row| market.price(good_of(row.template.as_str()), row.price)),
        Err(error) => error,
    }
}

/// The player bought something, so the place has less of it, or sold something.
fn traded(event: &Event<'_>) -> Result<(), i32> {
    let [Some(player), _] = event.actors() else {
        return Ok(());
    };
    let (Some(item), Some(kind)) = (fact(event.payload, "item"), fact(event.payload, "kind"))
    else {
        return Ok(());
    };
    let Some(place) = place_near(player)? else {
        return Ok(());
    };
    let mut market = market(place)?;
    let change = if kind == "bought" {
        -ONE_ITEM
    } else {
        ONE_ITEM
    };
    market.change(good_of(item), change);
    keep(place, &market)
}

/// A ship that docks brings cargo to the place where it is, and the cargo of a destroyed vehicle is
/// missing there.
fn flown(event: &Event<'_>) -> Result<(), i32> {
    let [Some(ship), _] = event.actors() else {
        return Ok(());
    };
    let Some(place) = place_near(ship)? else {
        return Ok(());
    };
    let docks = event.topic == "space.dock.granted";
    let mut market = market(place)?;
    market.change(OTHER, if docks { CARGO } else { -CARGO });
    keep(place, &market)
}

/// Hears `barter.completed`, what happens to ships, and what the players do on the Market
/// Terminal.
///
/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    let answer = |event: Event<'_>| match event.topic {
        "barter.completed" => traded(&event),
        "space.dock.granted" | "vehicle.destroyed" => flown(&event),
        _ => terminal::heard(&event),
    };
    match Event::read(input).map(answer) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => RPC_ERR_INVALID_BUFFER,
    }
}

/// The digits of `number`, written at the end of `text`.
fn digits(mut number: u32, text: &mut [u8; 10]) -> &[u8] {
    let mut from = text.len();
    loop {
        from -= 1;
        text[from] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            return &text[from..];
        }
    }
}

/// Answers `quote` with the price of an item in an area, in percent of the usual price. The
/// question is the name of the area, a space and the template of the item, such as
/// `danm13 g_w_blstrpstl001`.
///
/// # Safety
/// The host calls it with the question at `input` and room for the answer at `output`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_service_call(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let question = unsafe { question(input, input_len, output, output_len) };
    if question.ctx.method_id != method("quote") {
        return question.refuse(RPC_ERR_UNKNOWN_METHOD);
    }
    let asked = core::str::from_utf8(question.request).ok();
    let Some((area, item)) = asked.and_then(|text| text.split_once(' ')) else {
        return question.refuse(RPC_ERR_INVALID_BUFFER);
    };
    match market(place_of(area)) {
        Ok(market) => question.answer(digits(market.price(good_of(item), 100), &mut [0; 10])),
        Err(error) => question.refuse(error),
    }
}
