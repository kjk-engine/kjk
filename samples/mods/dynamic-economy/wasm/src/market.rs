//! The model of the markets. It has only whole numbers, so it gives the same result on every
//! computer.

/// How many places have a market.
pub const PLACES: usize = 20;
/// The kinds of goods: weapons, armour, medicine, parts and everything else.
pub const GOODS: usize = 5;
/// The kind of everything that is no weapon, armour, medicine or part. Most cargo is of this kind.
pub const OTHER: usize = 4;
/// The names of the kinds of goods, as the Market Terminal shows them.
pub const GOOD_NAMES: [&str; GOODS] = ["Weapons", "Armour", "Medicine", "Parts", "Other goods"];
/// The bytes of a market in the table.
pub const ROW: usize = GOODS * 4;

/// The usual stock. A stock is a number of millionths of it.
const USUAL: u32 = 1_000_000;
/// The stock at which a price is double, and the one at which it is half.
const LEAST: u32 = USUAL / 2;
const MOST: u32 = USUAL * 2;
/// The difference to the usual stock halves in this time.
pub const HALF_LIFE_S: u32 = 600;
/// In one second the stock goes this part of the way back. It is `HALF_LIFE_S / ln(2)`.
const RETURNS_S: i64 = 866;
/// Something happens in one of the places once in this many seconds.
pub const NEWS_S: u32 = 32;
/// How much one item that the player buys or sells changes the stock.
pub const ONE_ITEM: i64 = 20_000;
/// How much the cargo of one ship changes the stock.
pub const CARGO: i64 = 50_000;

/// The stock of each kind of goods in one place.
#[derive(Clone, Copy)]
pub struct Market {
    stock: [u32; GOODS],
}

impl Market {
    pub const USUAL: Market = Market {
        stock: [USUAL; GOODS],
    };

    /// A market at the start of a game, from one random number. Each stock is between 75% and
    /// 150% of the usual one.
    pub fn opening(random: u32) -> Self {
        let mut market = Self::USUAL;
        for (nth, stock) in market.stock.iter_mut().enumerate() {
            let part = random >> (nth * 6) & 63;
            *stock = USUAL / 4 * 3 + part * (USUAL * 3 / 4 / 63);
        }
        market
    }

    pub fn read(bytes: &[u8; ROW]) -> Self {
        let mut market = Self::USUAL;
        for (stock, of) in market.stock.iter_mut().zip(bytes.chunks_exact(4)) {
            *stock = u32::from_le_bytes([of[0], of[1], of[2], of[3]]);
        }
        market
    }

    pub fn write(&self) -> [u8; ROW] {
        let mut bytes = [0; ROW];
        for (stock, of) in self.stock.iter().zip(bytes.chunks_exact_mut(4)) {
            of.copy_from_slice(&stock.to_le_bytes());
        }
        bytes
    }

    /// The stock goes back toward the usual one for `seconds`, at most `HALF_LIFE_S`.
    pub fn recover(&mut self, seconds: u32) {
        for stock in &mut self.stock {
            let missing = i64::from(USUAL) - i64::from(*stock);
            let back = match seconds {
                HALF_LIFE_S => missing / 2,
                seconds => missing * i64::from(seconds) / RETURNS_S,
            };
            *stock = (i64::from(*stock) + back) as u32;
        }
    }

    /// Goods come (`change` above 0) or go.
    pub fn change(&mut self, good: usize, change: i64) {
        let stock = i64::from(self.stock[good]) + change;
        self.stock[good] = stock.clamp(i64::from(LEAST), i64::from(MOST)) as u32;
    }

    /// The stock of a kind of goods in percent of the usual one.
    pub fn stock(&self, good: usize) -> u32 {
        self.stock[good] / (USUAL / 100)
    }

    /// The price of something that usually costs `usual`. With half the stock it is double.
    pub fn price(&self, good: usize, usual: u32) -> u32 {
        let price = u64::from(usual) * u64::from(USUAL) / u64::from(self.stock[good]);
        u32::try_from(price).unwrap_or(u32::MAX)
    }
}

/// What a random number says about the markets: the place, the kind of goods, and how much of
/// them comes or goes. It is between 20% and 50% of the usual stock.
pub fn news(random: u32) -> (usize, usize, i64) {
    let place = random as usize % PLACES;
    let good = (random >> 8) as usize % GOODS;
    let size = i64::from(USUAL / 5) + i64::from(random >> 16 & 1023) * 300;
    let comes = random >> 31 == 1;
    (place, good, if comes { size } else { -size })
}

/// The first letters of the areas of KOTOR's planets.
const KOTOR: [&str; 10] = [
    "tar", "dan", "tat", "kas", "man", "kor", "lev", "unk", "sta", "liv",
];

/// How many of the places are in one of the two games. The first ones are in KOTOR.
pub const PLACES_OF_GAME: usize = PLACES / 2;

/// The names of the places, as the Market Terminal shows them.
pub const PLACE_NAMES: [&str; PLACES] = [
    "Taris",
    "Dantooine",
    "Tatooine",
    "Kashyyyk",
    "Manaan",
    "Korriban",
    "Leviathan",
    "Unknown World",
    "Star Forge",
    "Yavin Station",
    "Ebon Hawk",
    "Peragus",
    "Telos",
    "Nar Shaddaa",
    "Dxun",
    "Onderon",
    "Dantooine",
    "Korriban",
    "Ravager",
    "Malachor V",
];

/// The market of an area. KOTOR names its areas after the planet, and KOTOR 2 begins them with
/// a digit for it. An area of a mod gets one of the markets by its name.
pub fn place_of(module: &str) -> usize {
    let planet = KOTOR.iter().position(|planet| module.starts_with(planet));
    if let Some(planet) = planet {
        return planet;
    }
    match module.bytes().next() {
        Some(digit @ b'0'..=b'9') => KOTOR.len() + usize::from(digit - b'0'),
        _ => mod_abi::interop::method(module) as usize % PLACES,
    }
}

/// The kind of goods of an item, by the name of its template. A store can ask for the prices of many
/// items at once, so this goes through the name one time instead of once for each word.
pub fn good_of(template: &str) -> usize {
    let name = template.as_bytes();
    let rest = name.strip_prefix(b"g_").unwrap_or(name);
    match rest {
        [b'w', b'_', ..] => return 0,
        [b'a', b'_', ..] => return 1,
        _ => {}
    }
    let mut is_part = rest.starts_with(b"u_");
    for at in 0..name.len() {
        match name[at..] {
            [b'm', b'e', b'd', ..] | [b'a', b'd', b'r', b'n', ..] => return 2,
            [b'r', b'e', b'p', b'a', b'i', b'r', ..] | [b's', b'p', b'i', b'k', b'e', ..] => {
                is_part = true;
            }
            _ => {}
        }
    }
    if is_part { 3 } else { OTHER }
}
