//! The Market Terminal, a screen that shows the stock and the prices of the places
//! (`ui/screens/market_terminal.toml`).
//!
//! The game shows the screen and asks for the rows that the player sees. This module answers with
//! pages, and it hears the buttons. Several players can have the screen open at the same time.
//! Each of them chooses the goods for themselves.

use mod_abi::campaign::{CREDITS, Good, Leg, Name, Owner, economy};
use mod_abi::interop::{Event, SCOPE_HOST, Value, fact, store};
use mod_abi::screens::sim_screens as screens;
use mod_abi::screens::{Cell, MOST_PAGE_ROWS, PageWriter, Viewer};
use mod_abi::wasm::SIM_ERR_INVALID_CMD;

use crate::market::{GOOD_NAMES, GOODS, Market, PLACE_NAMES, PLACES, PLACES_OF_GAME};
use crate::{keep, market, markets, place_near};

/// The name of the screen, and of its only table.
const SCREEN: &str = "market_terminal";
const TABLE: &str = "goods";
/// The item that the terminal sells, and its kind of goods.
const MEDPAC: &str = "g_i_medeqpmnt01";
const MEDICINE: usize = 2;
/// The bytes of a page with [`MOST_PAGE_ROWS`] rows.
const PAGE: usize = 4_096;
/// The players who can have the screen open at the same time.
const VIEWERS: usize = 8;

/// What a player looks at.
#[derive(Clone, Copy)]
struct View {
    who: u32,
    /// The place where the player is.
    here: usize,
    /// The kind of goods that the player chose. `None` shows all of them.
    good: Option<usize>,
}

/// The name under which the module keeps what a player chose, such as `goods.17`.
struct Key([u8; 16], usize);

impl Key {
    fn of(who: u32) -> Self {
        let mut key = Self([0; 16], 6);
        key.0[..6].copy_from_slice(b"goods.");
        let mut digits = [0; 10];
        let mut count = 0;
        let mut rest = who;
        while count == 0 || rest > 0 {
            digits[count] = b'0' + (rest % 10) as u8;
            rest /= 10;
            count += 1;
        }
        for digit in digits[..count].iter().rev() {
            key.0[key.1] = *digit;
            key.1 += 1;
        }
        key
    }

    fn text(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("goods")
    }
}

impl View {
    /// What the player of the character `who` looks at. `None` when the character is gone.
    fn of(who: u32) -> Result<Option<Self>, i32> {
        let Some(here) = place_near(who)? else {
            return Ok(None);
        };
        let mut buffer = store::EMPTY;
        let chosen = store::get(SCOPE_HOST, Key::of(who).text(), &mut buffer)?;
        let chosen = chosen.and_then(Value::int).unwrap_or(0);
        Ok(Some(Self {
            who,
            here,
            good: usize::try_from(chosen - 1)
                .ok()
                .filter(|good| *good < GOODS),
        }))
    }

    fn total(&self) -> usize {
        match self.good {
            Some(_) => PLACES_OF_GAME,
            None => PLACES_OF_GAME * GOODS,
        }
    }

    /// The place and the kind of goods of a row. The places are those of the game that the
    /// player plays.
    fn row(&self, row: usize) -> (usize, usize) {
        let first = self.here / PLACES_OF_GAME * PLACES_OF_GAME;
        match self.good {
            Some(good) => (first + row, good),
            None => (first + row / GOODS, row % GOODS),
        }
    }

    /// Sends the player the rows from `first` on.
    fn send(&self, markets: &[Market; PLACES], first: usize, rows: usize) -> Result<(), i32> {
        let mut room = [0; PAGE];
        let total = self.total();
        let first = first.min(total);
        let page = PageWriter::new(&mut room, TABLE, first as u32, total as u32);
        let mut page = page.ok_or(SIM_ERR_INVALID_CMD)?;
        for row in first..(first + rows.min(MOST_PAGE_ROWS)).min(total) {
            let (place, good) = self.row(row);
            let market = &markets[place];
            let cells = [
                Cell::Text(if place == self.here { ">" } else { "" }),
                Cell::Text(PLACE_NAMES[place]),
                Cell::Text(GOOD_NAMES[good]),
                Cell::Number(market.stock(good).into()),
                Cell::Number(market.price(good, 100).into()),
            ];
            if !page.row((place * GOODS + good) as i64, &cells) {
                return Err(SIM_ERR_INVALID_CMD);
            }
        }
        screens::send_page(self.who, page.finish())
    }

    /// Tells the player what is above and below the table.
    fn describe(&self) -> Result<(), i32> {
        let shown = self.good.map_or("All goods", |good| GOOD_NAMES[good]);
        screens::set_value(self.who, "here", Value::Text(PLACE_NAMES[self.here]))?;
        screens::set_value(self.who, "shown", Value::Text(shown))?;
        if let Some(price) = price_of_medpac(self.here)? {
            screens::set_value(self.who, "medpac", Value::Int(price.into()))?;
        }
        Ok(())
    }
}

/// What a medpac costs in a place. `None` when the game has no such item.
fn price_of_medpac(place: usize) -> Result<Option<u32>, i32> {
    let usual = economy::cost(MEDPAC)?;
    let market = market(place)?;
    Ok(usual.map(|usual| market.price(MEDICINE, usual)))
}

fn say(who: u32, text: &str) -> Result<(), i32> {
    screens::set_value(who, "said", Value::Text(text))
}

/// The player pays for a medpac and gets it. Either both happen or none of them. The number of the
/// trade is the character of the player ([`heard`]).
fn buy(view: &View) -> Result<(), i32> {
    let Some(price) = price_of_medpac(view.here)? else {
        return say(view.who, "This terminal has no medpacs.");
    };
    let buyer = Some(Owner::Holder(view.who));
    let legs = [
        Leg {
            from: buyer,
            to: None,
            good: Good::Money {
                currency: CREDITS,
                amount: price,
            },
        },
        Leg {
            from: None,
            to: buyer,
            good: Good::Items {
                template: Name::new(MEDPAC).ok_or(SIM_ERR_INVALID_CMD)?,
                count: 1,
            },
        },
    ];
    economy::trade(view.who, view.who, &legs)
}

/// The number of a fact, such as `first`.
fn number(event: &Event<'_>, name: &str) -> usize {
    let number = fact(event.payload, name).and_then(|text| text.parse().ok());
    number.unwrap_or(0)
}

fn pressed(event: &Event<'_>, view: View) -> Result<(), i32> {
    let control = fact(event.payload, "control").unwrap_or("");
    match control {
        "BTN_MEDPAC" => buy(&view),
        // The buttons for the goods have the numbers 0 to 5.
        _ if control.starts_with("BTN_GOODS") => {
            let chosen = number(event, "number");
            store::set(
                SCOPE_HOST,
                Key::of(view.who).text(),
                Value::Int(chosen as i64),
            )?;
            let Some(view) = View::of(view.who)? else {
                return Ok(());
            };
            view.describe()?;
            view.send(&markets()?, 0, MOST_PAGE_ROWS)
        }
        _ => Ok(()),
    }
}

/// Hears what the player does on the screen, and whether a sale went well.
pub fn heard(event: &Event<'_>) -> Result<(), i32> {
    let who = if event.topic.starts_with("trade.") {
        // The answer to a trade names no character, so the number of the trade says who buys.
        fact(event.payload, "number").and_then(|number| number.parse().ok())
    } else {
        event.actors()[0]
    };
    let Some(who) = who else {
        return Ok(());
    };
    if event.topic == "screen.closed" {
        return store::remove(SCOPE_HOST, Key::of(who).text()).map(|_| ());
    }
    let Some(view) = View::of(who)? else {
        return Ok(());
    };
    match event.topic {
        "screen.opened" => view.describe(),
        "screen.page.asked" => {
            let [first, rows] = ["first", "rows"].map(|name| number(event, name));
            view.send(&markets()?, first, rows)
        }
        "screen.pressed" => pressed(event, view),
        "trade.accepted" => {
            let mut market = market(view.here)?;
            market.change(MEDICINE, -crate::market::ONE_ITEM);
            keep(view.here, &market)?;
            say(who, "You bought a medpac.")?;
            view.describe()?;
            view.send(&markets()?, 0, MOST_PAGE_ROWS)
        }
        "trade.refused" => match fact(event.payload, "reason") {
            Some("money") => say(who, "You have too few credits."),
            _ => say(who, "The terminal cannot sell this now."),
        },
        _ => Ok(()),
    }
}

/// Sends the new stock to everybody who has the screen open.
pub fn refresh(markets: &[Market; PLACES]) -> Result<(), i32> {
    let mut all = [Viewer::default(); VIEWERS];
    for viewer in screens::viewers(SCREEN, &mut all)? {
        if let Some(view) = View::of(viewer.who)? {
            view.send(markets, 0, MOST_PAGE_ROWS)?;
        }
    }
    Ok(())
}
