//! The capabilities `kjk.systems@1`, `kjk.economy@1` and `kjk.world@1`, and the campaign tables
//! of `kjk.store@1`.
//!
//! With `kjk.systems@1` a mod runs at a fixed rate, for example once a second. With
//! `kjk.economy@1` it reads money and items, asks for trades, and changes the prices of stores.
//! With `kjk.world@1` it reads the clock, quests, variables and places, and asks for changes of
//! them. A campaign table keeps many rows in the save.
//!
//! A mod never changes the game itself. It asks for a change, and the host carries it out after
//! all hooks of the tick or refuses it. The answer to a trade is an event
//! (`trade.accepted` or `trade.refused`). Any other change that is refused gives the event
//! `change.refused`.
//!
//! Like the functions of [`crate::interop`], these work only on the host. A function that is not
//! possible in a hook answers with [`crate::wasm::SIM_ERR_UNAVAILABLE`].

/// The capability that lets a mod run at a fixed rate.
pub const SYSTEMS_CAPABILITY: &str = "kjk.systems@1";
/// The capability that lets a mod read and change what characters and stores have.
pub const ECONOMY_CAPABILITY: &str = "kjk.economy@1";
/// The capability that lets a mod read and change the campaign.
pub const WORLD_CAPABILITY: &str = "kjk.world@1";

/// The module that the functions of `kjk.economy@1` are imported from.
pub const ECONOMY_MODULE: &str = "kjk_economy_v1";
/// The module that the functions of `kjk.world@1` are imported from.
pub const WORLD_MODULE: &str = "kjk_world_v1";

/// The hook of `kjk.systems@1` for the work of one period.
pub const EXPORT_SYSTEM_TICK: &str = "kjk_system_tick";
/// The hook of `kjk.systems@1` for a skip of the campaign's clock.
pub const EXPORT_TIME_ADVANCE: &str = "kjk_on_time_advance";
/// The hook of `kjk.economy@1` that changes the prices of a store.
pub const EXPORT_PRICE_QUOTE: &str = "kjk_price_quote";

/// `table_get(table, key, key_len, out, cap) -> length`
pub const IMPORT_TABLE_GET: &str = "table_get";
/// `table_set(table, key, key_len, value, value_len) -> 0`
pub const IMPORT_TABLE_SET: &str = "table_set";
/// `table_remove(table, key, key_len) -> 1 if the row was there`
pub const IMPORT_TABLE_REMOVE: &str = "table_remove";
/// `table_len(table) -> rows`
pub const IMPORT_TABLE_LEN: &str = "table_len";
/// `table_scan(table, start, start_len, out, cap, max_rows) -> rows`
pub const IMPORT_TABLE_SCAN: &str = "table_scan";

/// `read_purse(owner_kind, owner, currency, out) -> 0`
pub const IMPORT_READ_PURSE: &str = "read_purse";
/// `query_inventory(owner_kind, owner, skip, out, max_rows) -> rows`
pub const IMPORT_QUERY_INVENTORY: &str = "query_inventory";
/// `read_store_stock(store, skip, out, max_rows) -> rows`
pub const IMPORT_READ_STORE_STOCK: &str = "read_store_stock";
/// `read_item_base_cost(template, template_len) -> cost`
pub const IMPORT_READ_ITEM_BASE_COST: &str = "read_item_base_cost";
/// `request_trade(trade, trade_len) -> 0`
pub const IMPORT_REQUEST_TRADE: &str = "request_trade";
/// `adjust_store_stock(store, template, template_len, change) -> 0`
pub const IMPORT_ADJUST_STORE_STOCK: &str = "adjust_store_stock";

/// `read_campaign_clock(out) -> 0`
pub const IMPORT_READ_CAMPAIGN_CLOCK: &str = "read_campaign_clock";
/// `read_current_location(who, out) -> 0`
pub const IMPORT_READ_CURRENT_LOCATION: &str = "read_current_location";
/// `find_object(tag, tag_len, nth) -> id`
pub const IMPORT_FIND_OBJECT: &str = "find_object";
/// `read_journal_stage(quest, quest_len) -> stage`
pub const IMPORT_READ_JOURNAL_STAGE: &str = "read_journal_stage";
/// `read_global_var(name, name_len, out, cap) -> length`
pub const IMPORT_READ_GLOBAL_VAR: &str = "read_global_var";
/// `advance_campaign_clock(seconds) -> 0`
pub const IMPORT_ADVANCE_CAMPAIGN_CLOCK: &str = "advance_campaign_clock";
/// `set_journal_stage(quest, quest_len, stage) -> 0`
pub const IMPORT_SET_JOURNAL_STAGE: &str = "set_journal_stage";
/// `spawn_encounter(name, name_len, near) -> 0`
pub const IMPORT_SPAWN_ENCOUNTER: &str = "spawn_encounter";
/// `despawn_mod_entity(id) -> 0`
pub const IMPORT_DESPAWN_MOD_ENTITY: &str = "despawn_mod_entity";

/// The words for how often a system runs (`[wasm.system] cadence`): in every tick, 25 times, 5
/// times and once in a second, once in a minute, and only for events and time skips.
pub const CADENCES: [&str; 6] = ["every_tick", "hz25", "hz5", "hz1", "minute", "event_only"];

/// What `kjk_system_tick` and `kjk_on_time_advance` give when the work is done.
pub const SYSTEM_DONE: i32 = 0;
/// What they give when the work goes on. The host calls again in the next tick, with the bytes
/// that the call wrote to its output.
pub const SYSTEM_MORE: i32 = 1;

/// The bytes that say where a system goes on. They are zero when its work begins.
pub const CURSOR_BYTES: usize = 16;

/// The most bytes that the tables of one mod can have, by what it declares.
pub const MOST_TABLE_BYTES_OF_MOD: u64 = 4 << 20;
/// The most bytes of one row's value.
pub const MOST_TABLE_VALUE_BYTES: u16 = 1024;
/// The most tables of one mod.
pub const MOST_TABLES: usize = 32;

/// The most living creatures that mods made in one area, and so the most of one encounter.
pub const MOST_CREATURES: usize = 32;
/// The farthest that a creature of an encounter can appear from the character, in metres.
pub const MOST_ENCOUNTER_RANGE_M: f32 = 100.0;

/// The most parts of one trade.
pub const MOST_LEGS: usize = 16;
/// The most trades of one mod that wait for an answer at the same time.
pub const MOST_WAITING_TRADES: usize = 256;
/// The most purses that a campaign has beside those of KOTOR.
pub const MOST_PURSES: usize = 16_384;
/// The most items that one part of a trade can make when these items do not stack.
pub const MOST_NEW_ITEMS: usize = 1024;
/// The most items of a campaign with which mods can still make new ones. Items that stack count
/// once for each stack.
pub const MOST_ITEMS: usize = 65_536;
/// The most quests of the journal with which mods can still begin another one.
pub const MOST_QUESTS: usize = 4096;
/// The most prices of one call of `kjk_price_quote`.
pub const MOST_PRICES: usize = 64;

/// The fuel of a function for each row that it reads, besides what the function costs itself.
pub const FUEL_ROW: u64 = 50;
/// The fuel of a request, such as a trade.
pub const FUEL_REQUEST: u64 = 2_000;

/// The most fuel of one call of `kjk_system_tick` and `kjk_on_time_advance`.
pub const SYSTEM_FUEL: u64 = 250_000;

/// The fuel of one call of `kjk_price_quote`.
pub const PRICE_FUEL: u64 = 250_000;

/// The number of a name, such as a currency or a faction. Capital and small letters give the
/// same number.
pub const fn name_number(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let (mut hash, mut at) = (0xcbf2_9ce4_8422_2325_u64, 0);
    while at < bytes.len() {
        hash ^= bytes[at].to_ascii_lowercase() as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        at += 1;
    }
    hash
}

/// The number of KOTOR's money.
pub const CREDITS: u64 = name_number("credits");

/// The names of an item's template or of a module: a length and at most 31 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name([u8; 32]);

impl Name {
    pub const EMPTY: Name = Name([0; 32]);
    /// The most bytes of a name.
    pub const MOST_BYTES: usize = 31;

    /// `None` when `text` is too long.
    pub fn new(text: &str) -> Option<Name> {
        let mut out = [0; 32];
        out[0] = u8::try_from(text.len()).ok()?;
        out.get_mut(1..=text.len())?
            .copy_from_slice(text.as_bytes());
        Some(Name(out))
    }

    pub fn as_str(&self) -> &str {
        let end = 1 + usize::from(self.0[0]);
        let bytes = self.0.get(1..end).unwrap_or(&[]);
        core::str::from_utf8(bytes).unwrap_or("")
    }
}

/// Whom something belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// Everybody in this world.
    World,
    /// Characters who play together. The party is the group 0.
    Group(u32),
    /// A faction or a guild, by the number of its name ([`name_number`]).
    Faction(u64),
    /// One character, or a thing that can hold something, such as a store or a chest.
    Holder(u32),
    /// The same by its permanent number (`interop::permanent_id`). Money for a character who
    /// is somewhere else waits until the character comes.
    Character(u64),
}

/// The kind that stands for nobody in a part of a trade.
pub const NOBODY: u32 = u32::MAX;

impl Owner {
    pub const PARTY: Owner = Owner::Group(0);

    /// The owner as two numbers: the kind and which one.
    pub const fn numbers(self) -> (u32, u64) {
        match self {
            Owner::World => (0, 0),
            Owner::Group(group) => (1, group as u64),
            Owner::Faction(name) => (2, name),
            Owner::Holder(id) => (3, id as u64),
            Owner::Character(permanent) => (4, permanent),
        }
    }

    pub fn of_numbers(kind: u32, which: u64) -> Option<Owner> {
        Some(match kind {
            0 if which == 0 => Owner::World,
            1 => Owner::Group(u32::try_from(which).ok()?),
            2 => Owner::Faction(which),
            3 => Owner::Holder(u32::try_from(which).ok()?),
            4 => Owner::Character(which),
            _ => return None,
        })
    }
}

/// What one part of a trade moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Good {
    Money { currency: u64, amount: u32 },
    Items { template: Name, count: u32 },
}

/// One part of a trade. Something without a `from` is new, and something without a `to` is gone
/// afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leg {
    pub from: Option<Owner>,
    pub to: Option<Owner>,
    pub good: Good,
}

const LEG_BYTES: usize = 64;
const TRADE_HEAD: usize = 16;
/// The most bytes of a trade.
pub const MOST_TRADE_BYTES: usize = TRADE_HEAD + MOST_LEGS * LEG_BYTES;

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

impl Leg {
    fn write(&self, out: &mut [u8]) {
        let owner = |owner: Option<Owner>| owner.map_or((NOBODY, 0), Owner::numbers);
        let ((from_kind, from), (to_kind, to)) = (owner(self.from), owner(self.to));
        out[..LEG_BYTES].fill(0);
        out[0..4].copy_from_slice(&from_kind.to_le_bytes());
        out[4..8].copy_from_slice(&to_kind.to_le_bytes());
        out[8..16].copy_from_slice(&from.to_le_bytes());
        out[16..24].copy_from_slice(&to.to_le_bytes());
        let (kind, count) = match self.good {
            Good::Money { currency, amount } => {
                out[32..40].copy_from_slice(&currency.to_le_bytes());
                (0_u32, amount)
            }
            Good::Items { template, count } => {
                out[32..64].copy_from_slice(&template.0);
                (1, count)
            }
        };
        out[24..28].copy_from_slice(&kind.to_le_bytes());
        out[28..32].copy_from_slice(&count.to_le_bytes());
    }

    fn read(bytes: &[u8]) -> Option<Leg> {
        let owner = |kind: u32, which: u64| match kind {
            NOBODY => Some(None),
            kind => Owner::of_numbers(kind, which).map(Some),
        };
        let count = word(bytes, 28)?;
        Some(Leg {
            from: owner(word(bytes, 0)?, long(bytes, 8)?)?,
            to: owner(word(bytes, 4)?, long(bytes, 16)?)?,
            good: match word(bytes, 24)? {
                0 => Good::Money {
                    currency: long(bytes, 32)?,
                    amount: count,
                },
                1 => Good::Items {
                    template: Name(bytes.get(32..64)?.try_into().ok()?),
                    count,
                },
                _ => return None,
            },
        })
    }
}

/// Writes a trade into `out` and gives its length. `number` is the mod's own number for it, and
/// `actor` the character who acts. `None` when it has too many parts.
pub fn put_trade(
    number: u32,
    actor: u32,
    legs: &[Leg],
    out: &mut [u8; MOST_TRADE_BYTES],
) -> Option<usize> {
    if legs.len() > MOST_LEGS {
        return None;
    }
    out[..TRADE_HEAD].fill(0);
    out[0..4].copy_from_slice(&number.to_le_bytes());
    out[4..8].copy_from_slice(&actor.to_le_bytes());
    out[8..12].copy_from_slice(&(legs.len() as u32).to_le_bytes());
    let (places, _) = out[TRADE_HEAD..].as_chunks_mut::<LEG_BYTES>();
    for (leg, at) in legs.iter().zip(places) {
        leg.write(at);
    }
    Some(TRADE_HEAD + legs.len() * LEG_BYTES)
}

/// The number and the actor of a trade that [`put_trade`] wrote.
pub fn trade_head(bytes: &[u8]) -> Option<(u32, u32)> {
    let legs = word(bytes, 8)? as usize;
    let is_whole = legs <= MOST_LEGS && bytes.len() == TRADE_HEAD + legs * LEG_BYTES;
    is_whole.then_some((word(bytes, 0)?, word(bytes, 4)?))
}

/// The parts of a trade that [`put_trade`] wrote. A part is `None` when nobody could read it.
pub fn trade_legs(bytes: &[u8]) -> impl Iterator<Item = Option<Leg>> + '_ {
    let legs = bytes.get(TRADE_HEAD..).unwrap_or(&[]);
    legs.as_chunks::<LEG_BYTES>()
        .0
        .iter()
        .map(|leg| Leg::read(leg))
}

/// Some equal items of an owner.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemRow {
    pub template: Name,
    pub count: u32,
    /// Bit 0 says that the owner, which is a store then, never runs out of it.
    pub flags: u32,
}

impl ItemRow {
    pub const EMPTY: ItemRow = ItemRow {
        template: Name::EMPTY,
        count: 0,
        flags: 0,
    };
    pub const BYTES: usize = size_of::<ItemRow>();
    /// The store never runs out of the item.
    pub const ENDLESS: u32 = 1;

    pub fn to_bytes(&self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..32].copy_from_slice(&self.template.0);
        out[32..36].copy_from_slice(&self.count.to_le_bytes());
        out[36..40].copy_from_slice(&self.flags.to_le_bytes());
        out
    }
}

/// Where a character is.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The name of the area's module.
    pub module: Name,
    /// The number of the area in a game with several areas at once.
    pub cell: u32,
    /// In metres from the origin of the area.
    pub at_m: [f32; 3],
}

impl Place {
    pub const NOWHERE: Place = Place {
        module: Name::EMPTY,
        cell: 0,
        at_m: [0.0; 3],
    };
    pub const BYTES: usize = size_of::<Place>();

    pub fn to_bytes(&self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..32].copy_from_slice(&self.module.0);
        out[32..36].copy_from_slice(&self.cell.to_le_bytes());
        for (at, value) in out[36..48].as_chunks_mut::<4>().0.iter_mut().zip(self.at_m) {
            at.copy_from_slice(&value.to_bits().to_le_bytes());
        }
        out
    }
}

/// The input of `kjk_system_tick` and `kjk_on_time_advance`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemCtx {
    /// The time that the game has run, in milliseconds.
    pub now_ms: u64,
    /// The campaign's clock in milliseconds. It also counts the time that was skipped.
    pub campaign_ms: u64,
    pub tick: u64,
    /// How many seconds of the campaign were skipped. It is 0 in `kjk_system_tick`.
    pub skipped_s: u32,
    pub reserved: u32,
    /// What the last call wrote when it gave [`SYSTEM_MORE`].
    pub cursor: [u8; CURSOR_BYTES],
    pub more_reserved: [u64; 2],
}

impl SystemCtx {
    pub const BYTES: usize = size_of::<SystemCtx>();

    pub fn put(&self, out: &mut [u8]) {
        out[..Self::BYTES].fill(0);
        out[0..8].copy_from_slice(&self.now_ms.to_le_bytes());
        out[8..16].copy_from_slice(&self.campaign_ms.to_le_bytes());
        out[16..24].copy_from_slice(&self.tick.to_le_bytes());
        out[24..28].copy_from_slice(&self.skipped_s.to_le_bytes());
        out[32..48].copy_from_slice(&self.cursor);
    }
}

/// The head of the input of `kjk_price_quote`. The rows follow it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PriceCtx {
    pub now_ms: u64,
    pub campaign_ms: u64,
    pub store: u32,
    /// The character who trades.
    pub trader: u32,
    /// 1 when the trader buys from the store, and 0 when the trader sells to it.
    pub is_buying: u32,
    /// How many rows follow.
    pub rows: u32,
    pub reserved: [u64; 2],
}

impl PriceCtx {
    pub const BYTES: usize = size_of::<PriceCtx>();

    pub fn put(&self, out: &mut [u8]) {
        out[..Self::BYTES].fill(0);
        out[0..8].copy_from_slice(&self.now_ms.to_le_bytes());
        out[8..16].copy_from_slice(&self.campaign_ms.to_le_bytes());
        out[16..20].copy_from_slice(&self.store.to_le_bytes());
        out[20..24].copy_from_slice(&self.trader.to_le_bytes());
        out[24..28].copy_from_slice(&self.is_buying.to_le_bytes());
        out[28..32].copy_from_slice(&self.rows.to_le_bytes());
    }
}

/// The price of one kind of item.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriceRow {
    pub template: Name,
    /// What the item is worth by the game's data, before the store's markup.
    pub cost: u32,
    /// What the trader pays or gets for one, as the mods before this one left it.
    pub price: u32,
    /// How many of it the seller has. A store that never runs out of it has `u32::MAX`.
    pub count: u32,
    pub reserved: u32,
}

impl PriceRow {
    pub const BYTES: usize = size_of::<PriceRow>();

    pub fn put(&self, out: &mut [u8]) {
        out[..32].copy_from_slice(&self.template.0);
        out[32..36].copy_from_slice(&self.cost.to_le_bytes());
        out[36..40].copy_from_slice(&self.price.to_le_bytes());
        out[40..44].copy_from_slice(&self.count.to_le_bytes());
        out[44..48].fill(0);
    }
}

/// The work of a call of `kjk_system_tick` or `kjk_on_time_advance`.
pub struct Work<'a> {
    pub ctx: SystemCtx,
    cursor: &'a mut [u8; CURSOR_BYTES],
}

/// Reads the arguments of `kjk_system_tick` and `kjk_on_time_advance`.
///
/// # Safety
/// The arguments must be the ones that the host gave to the hook, and nothing else may refer to
/// the output while the work lives.
pub unsafe fn work<'a>(input: *const u8, output: *mut u8) -> Work<'a> {
    // SAFETY: the host writes a `SystemCtx` at `input`, aligned to 8, and gives 16 bytes at
    // `output`.
    unsafe {
        Work {
            ctx: input.cast::<SystemCtx>().read(),
            cursor: &mut *output.cast(),
        }
    }
}

impl Work<'_> {
    /// The number with which the last call ended ([`Work::go_on`]). It is 0 when the work
    /// begins.
    pub fn at(&self) -> u64 {
        long(&self.ctx.cursor, 0).unwrap_or(0)
    }

    /// The work is done. Gives the result of the hook.
    pub fn done(self) -> i32 {
        SYSTEM_DONE
    }

    /// The work goes on with the number `at` in the next call. Gives the result of the hook.
    pub fn go_on(self, at: u64) -> i32 {
        self.cursor.fill(0);
        self.cursor[..8].copy_from_slice(&at.to_le_bytes());
        SYSTEM_MORE
    }

    /// The work goes on with these bytes in the next call. Gives the result of the hook.
    pub fn go_on_with(self, cursor: [u8; CURSOR_BYTES]) -> i32 {
        *self.cursor = cursor;
        SYSTEM_MORE
    }
}

/// The prices that a store asks for.
pub struct Prices<'a> {
    pub ctx: PriceCtx,
    pub rows: &'a [PriceRow],
    out: &'a mut [u32],
}

/// Reads the arguments of `kjk_price_quote`.
///
/// # Safety
/// The arguments must be the ones that the host gave to the hook, and nothing else may refer to
/// the output while the prices live.
pub unsafe fn prices<'a>(input: *const u8, output: *mut u8) -> Prices<'a> {
    // SAFETY: the host writes a `PriceCtx` at `input`, aligned to 8, then `rows` rows, and gives
    // 4 bytes for each row at `output`.
    unsafe {
        let ctx = input.cast::<PriceCtx>().read();
        let rows = input.add(PriceCtx::BYTES).cast::<PriceRow>();
        Prices {
            ctx,
            rows: core::slice::from_raw_parts(rows, ctx.rows as usize),
            out: core::slice::from_raw_parts_mut(output.cast::<u32>(), ctx.rows as usize),
        }
    }
}

impl Prices<'_> {
    /// Sets each price to what `price` gives for its row. Gives the result of the hook.
    pub fn answer(self, mut price: impl FnMut(&PriceRow) -> u32) -> i32 {
        for (row, out) in self.rows.iter().zip(self.out) {
            *out = price(row);
        }
        0
    }
}

/// The functions for campaign tables, for a mod to call. They belong to `kjk.store@1`. A table
/// is named by `crate::interop::method` of its name in `mod.toml`. An error is one of the
/// `SIM_ERR_*` numbers.
#[cfg(target_arch = "wasm32")]
pub mod table {
    use crate::wasm::SIM_ERR_NOT_FOUND;

    #[link(wasm_import_module = "kjk_store_v1")]
    unsafe extern "C" {
        fn table_get(table: u32, key: *const u8, key_len: u32, out: *mut u8, cap: u32) -> i32;
        fn table_set(table: u32, key: *const u8, key_len: u32, value: *const u8, len: u32) -> i32;
        fn table_remove(table: u32, key: *const u8, key_len: u32) -> i32;
        fn table_len(table: u32) -> i32;
        fn table_scan(
            table: u32,
            start: *const u8,
            start_len: u32,
            out: *mut u8,
            cap: u32,
            max_rows: u32,
        ) -> i32;
    }

    /// Reads the row of `key` into `out` and gives its length. `None` when there is no such row.
    pub fn get(table: u32, key: &[u8], out: &mut [u8]) -> Result<Option<usize>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        let status = unsafe {
            table_get(
                table,
                key.as_ptr(),
                key.len() as u32,
                out.as_mut_ptr(),
                out.len() as u32,
            )
        };
        match status {
            SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            length => Ok(Some(length as usize)),
        }
    }

    /// Sets the row of `key`.
    pub fn set(table: u32, key: &[u8], value: &[u8]) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe {
            table_set(
                table,
                key.as_ptr(),
                key.len() as u32,
                value.as_ptr(),
                value.len() as u32,
            )
        };
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// Removes the row of `key`. Whether it was there.
    pub fn remove(table: u32, key: &[u8]) -> Result<bool, i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe { table_remove(table, key.as_ptr(), key.len() as u32) };
        if status < 0 {
            Err(status)
        } else {
            Ok(status > 0)
        }
    }

    /// How many rows the table has.
    pub fn len(table: u32) -> Result<usize, i32> {
        // SAFETY: the host defines the import with this signature.
        let status = unsafe { table_len(table) };
        if status < 0 {
            Err(status)
        } else {
            Ok(status as usize)
        }
    }

    /// Reads at most `max_rows` rows into `out`, in the order of their keys, from the first one
    /// that is not before `start`. It stops earlier when `out` is full.
    pub fn scan<'a>(
        table: u32,
        start: &[u8],
        out: &'a mut [u8],
        max_rows: usize,
    ) -> Result<super::Rows<'a>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        let status = unsafe {
            table_scan(
                table,
                start.as_ptr(),
                start.len() as u32,
                out.as_mut_ptr(),
                out.len() as u32,
                max_rows as u32,
            )
        };
        if status < 0 {
            Err(status)
        } else {
            Ok(super::Rows::new(out, status as usize))
        }
    }
}

/// The rows that `table_scan` gave, each as its key and its value.
pub struct Rows<'a> {
    bytes: &'a [u8],
    left: usize,
}

impl<'a> Rows<'a> {
    pub fn new(bytes: &'a [u8], rows: usize) -> Self {
        Self { bytes, left: rows }
    }
}

/// The bytes that `table_scan` writes for a row before its key: the lengths of the key and of
/// the value.
pub const ROW_HEAD: usize = 4;

impl<'a> Iterator for Rows<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        self.left = self.left.checked_sub(1)?;
        let (head, rest) = self.bytes.split_first_chunk::<ROW_HEAD>()?;
        let half = |at: usize| usize::from(u16::from_le_bytes([head[at], head[at + 1]]));
        let (key, rest) = rest.split_at_checked(half(0))?;
        let (value, rest) = rest.split_at_checked(half(2))?;
        self.bytes = rest;
        Some((key, value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.left))
    }
}

/// The functions of `kjk.economy@1`, for a mod to call. An error is one of the `SIM_ERR_*`
/// numbers.
#[cfg(target_arch = "wasm32")]
pub mod economy {
    use super::{ItemRow, Leg, MOST_TRADE_BYTES, Owner, put_trade};
    use crate::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND};

    #[link(wasm_import_module = "kjk_economy_v1")]
    unsafe extern "C" {
        fn read_purse(kind: u32, which: u64, currency: u64, out: *mut i64) -> i32;
        fn query_inventory(kind: u32, which: u64, skip: u32, out: *mut ItemRow, rows: u32) -> i32;
        fn read_store_stock(store: u32, skip: u32, out: *mut ItemRow, rows: u32) -> i32;
        fn read_item_base_cost(template: *const u8, len: u32) -> i32;
        fn request_trade(trade: *const u8, len: u32) -> i32;
        fn adjust_store_stock(store: u32, template: *const u8, len: u32, change: i32) -> i32;
    }

    /// The money of an owner. A purse that nobody used has 0. The credits of a character of the
    /// party are those that the character can spend, whoever they belong to.
    pub fn money(owner: Owner, currency: u64) -> Result<i64, i32> {
        let (kind, which) = owner.numbers();
        let mut out = 0;
        // SAFETY: the host defines the import with this signature and writes 8 bytes.
        let status = unsafe { read_purse(kind, which, currency, &raw mut out) };
        if status < 0 { Err(status) } else { Ok(out) }
    }

    /// Reads what an owner has into `rows`, sorted by the names of the items, without the first
    /// `skip` kinds. Gives how many rows it wrote. Each call uses fuel for all kinds that the owner
    /// has ([`super::FUEL_ROW`]), so a call with many rows uses less than many calls with a few.
    pub fn items(owner: Owner, skip: u32, rows: &mut [ItemRow]) -> Result<usize, i32> {
        let (kind, which) = owner.numbers();
        // SAFETY: the host defines the import with this signature and writes at most
        // `rows.len()` rows.
        let status =
            unsafe { query_inventory(kind, which, skip, rows.as_mut_ptr(), rows.len() as u32) };
        if status < 0 {
            Err(status)
        } else {
            Ok(status as usize)
        }
    }

    /// The same for the stock of a store.
    pub fn stock(store: u32, skip: u32, rows: &mut [ItemRow]) -> Result<usize, i32> {
        // SAFETY: the host defines the import with this signature and writes at most
        // `rows.len()` rows.
        let status = unsafe { read_store_stock(store, skip, rows.as_mut_ptr(), rows.len() as u32) };
        if status < 0 {
            Err(status)
        } else {
            Ok(status as usize)
        }
    }

    /// What an item is worth by the game's data. `None` when the area does not know it.
    pub fn cost(template: &str) -> Result<Option<u32>, i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        match unsafe { read_item_base_cost(template.as_ptr(), template.len() as u32) } {
            SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            cost => Ok(Some(cost as u32)),
        }
    }

    /// Asks for a trade. The host carries out all parts or none, and the mod receives the event
    /// `trade.accepted` or `trade.refused` with `number` on a later tick. `actor` is the
    /// character who acts.
    pub fn trade(number: u32, actor: u32, legs: &[Leg]) -> Result<(), i32> {
        let mut out = [0; MOST_TRADE_BYTES];
        let len = put_trade(number, actor, legs, &mut out).ok_or(SIM_ERR_INVALID_CMD)?;
        // SAFETY: the host defines the import with this signature and only reads.
        let status = unsafe { request_trade(out.as_ptr(), len as u32) };
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// Asks that a store gets `change` more of an item, or has less of it.
    pub fn restock(store: u32, template: &str, change: i32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        let status =
            unsafe { adjust_store_stock(store, template.as_ptr(), template.len() as u32, change) };
        if status < 0 { Err(status) } else { Ok(()) }
    }
}

/// The functions of `kjk.world@1`, for a mod to call. An error is one of the `SIM_ERR_*`
/// numbers.
#[cfg(target_arch = "wasm32")]
pub mod world {
    use super::Place;
    use crate::interop::Value;
    use crate::interop::store::Buffer;
    use crate::wasm::SIM_ERR_NOT_FOUND;

    #[link(wasm_import_module = "kjk_world_v1")]
    unsafe extern "C" {
        fn read_campaign_clock(out: *mut u64) -> i32;
        fn read_current_location(who: u32, out: *mut Place) -> i32;
        fn find_object(tag: *const u8, len: u32, nth: u32) -> i32;
        fn read_journal_stage(quest: *const u8, len: u32) -> i32;
        fn read_global_var(name: *const u8, len: u32, out: *mut u8, cap: u32) -> i32;
        fn advance_campaign_clock(seconds: u32) -> i32;
        fn set_journal_stage(quest: *const u8, len: u32, stage: u32) -> i32;
        fn spawn_encounter(name: *const u8, len: u32, near: u32) -> i32;
        fn despawn_mod_entity(id: u32) -> i32;
    }

    fn maybe(status: i32) -> Result<Option<u32>, i32> {
        match status {
            SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            value => Ok(Some(value as u32)),
        }
    }

    fn asked(status: i32) -> Result<(), i32> {
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// The campaign's clock in milliseconds. It also counts the time that was skipped.
    pub fn clock() -> Result<u64, i32> {
        let mut out = 0;
        // SAFETY: the host defines the import with this signature and writes 8 bytes.
        asked(unsafe { read_campaign_clock(&raw mut out) })?;
        Ok(out)
    }

    /// Where a character or a thing is.
    pub fn place(who: u32) -> Result<Option<Place>, i32> {
        let mut out = Place::NOWHERE;
        // SAFETY: the host defines the import with this signature and writes one place.
        let found = maybe(unsafe { read_current_location(who, &raw mut out) })?;
        Ok(found.map(|_| out))
    }

    /// The object number `nth` with this tag.
    pub fn find(tag: &str, nth: u32) -> Result<Option<u32>, i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        maybe(unsafe { find_object(tag.as_ptr(), tag.len() as u32, nth) })
    }

    /// The stage that a quest of the journal has reached.
    pub fn quest(quest: &str) -> Result<Option<u32>, i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        maybe(unsafe { read_journal_stage(quest.as_ptr(), quest.len() as u32) })
    }

    /// The value of one of the game's global variables.
    pub fn global<'a>(name: &str, buffer: &'a mut Buffer) -> Result<Option<Value<'a>>, i32> {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // bytes.
        let status = unsafe {
            read_global_var(
                name.as_ptr(),
                name.len() as u32,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
            )
        };
        Ok(maybe(status)?.and_then(|length| Value::decode(&buffer[..length as usize])))
    }

    /// Asks that the campaign's clock goes forward.
    pub fn skip_time(seconds: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { advance_campaign_clock(seconds) })
    }

    /// Asks that a quest of the journal reaches a stage.
    pub fn set_quest(quest: &str, stage: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        asked(unsafe { set_journal_stage(quest.as_ptr(), quest.len() as u32, stage) })
    }

    /// Asks for the creatures of the encounter `name` (`[encounters.<name>]` in `mod.toml`) near
    /// a character.
    pub fn encounter(name: &str, near: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and only reads.
        asked(unsafe { spawn_encounter(name.as_ptr(), name.len() as u32, near) })
    }

    /// Asks that a creature of one of the mod's encounters disappears.
    pub fn despawn(creature: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { despawn_mod_entity(creature) })
    }
}

const _: () = {
    assert!(size_of::<ItemRow>() == 40);
    assert!(size_of::<Place>() == 48);
    assert!(size_of::<SystemCtx>() == 64);
    assert!(size_of::<PriceCtx>() == 48);
    assert!(size_of::<PriceRow>() == 48);
    let prices = PriceCtx::BYTES + MOST_PRICES * (PriceRow::BYTES + 4);
    assert!(prices <= crate::wasm::IO_BYTES);
};
