//! The functions of campaign tables (`kjk.store@1`), of `kjk.economy@1` and of `kjk.world@1`
//! that a module can import (`mod_abi::campaign`).
//!
//! They need a `ColdCx` like the functions in `cold`. A hook that cannot see the campaign, such
//! as `kjk_combat_tick`, gets `SIM_ERR_UNAVAILABLE`. `kjk_on_action` gets
//! `SIM_ERR_PAUSED_FORBIDDEN` when it asks for a change while the game is paused.

use mod_abi::campaign::{
    ECONOMY_MODULE, FUEL_REQUEST, FUEL_ROW, IMPORT_ADJUST_STORE_STOCK,
    IMPORT_ADVANCE_CAMPAIGN_CLOCK, IMPORT_DESPAWN_MOD_ENTITY, IMPORT_FIND_OBJECT,
    IMPORT_QUERY_INVENTORY, IMPORT_READ_CAMPAIGN_CLOCK, IMPORT_READ_CURRENT_LOCATION,
    IMPORT_READ_GLOBAL_VAR, IMPORT_READ_ITEM_BASE_COST, IMPORT_READ_JOURNAL_STAGE,
    IMPORT_READ_PURSE, IMPORT_READ_STORE_STOCK, IMPORT_REQUEST_TRADE, IMPORT_SET_JOURNAL_STAGE,
    IMPORT_SPAWN_ENCOUNTER, IMPORT_TABLE_GET, IMPORT_TABLE_LEN, IMPORT_TABLE_REMOVE,
    IMPORT_TABLE_SCAN, IMPORT_TABLE_SET, ItemRow, MOST_TABLE_VALUE_BYTES, MOST_TRADE_BYTES, Name,
    Place, WORLD_MODULE, trade_head, trade_legs,
};
use mod_abi::interop::{FUEL_CHANGE, FUEL_FIND, FUEL_READ, STORE_MODULE};
use mod_abi::wasm::{
    SIM_ERR_INVALID_CMD, SIM_ERR_INVALID_PTR, SIM_ERR_LIMIT, SIM_ERR_NOT_FOUND,
    SIM_ERR_PAUSED_FORBIDDEN, SIM_ERR_PERMISSION, SIM_ERR_UNAVAILABLE,
};
use sim_core::campaign::{Campaign, Leg, Owner, PurseId, Request, Stack, Trade};
use sim_core::tables::TableError;
use sim_core::{InternId, SimId};
use wasmparser::ValType;
use wasmtime::Linker;

use crate::cold::{C, answer, encoded, read, refused, text, with_cx, write};
use crate::guest::Limits;
use crate::sim_v7::consume_host_fuel;

/// The most bytes of a key in a table.
const MOST_KEY_BYTES: usize = 64;
/// The most bytes of the name of an item, an object, a quest, a variable or an encounter.
const MOST_NAME_BYTES: usize = 128;

const I: ValType = ValType::I32;
const L: ValType = ValType::I64;

/// Every function with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 20] = [
    (STORE_MODULE, IMPORT_TABLE_GET, &[I; 5]),
    (STORE_MODULE, IMPORT_TABLE_SET, &[I; 5]),
    (STORE_MODULE, IMPORT_TABLE_REMOVE, &[I; 3]),
    (STORE_MODULE, IMPORT_TABLE_LEN, &[I; 1]),
    (STORE_MODULE, IMPORT_TABLE_SCAN, &[I; 6]),
    (ECONOMY_MODULE, IMPORT_READ_PURSE, &[I, L, L, I]),
    (ECONOMY_MODULE, IMPORT_QUERY_INVENTORY, &[I, L, I, I, I]),
    (ECONOMY_MODULE, IMPORT_READ_STORE_STOCK, &[I; 4]),
    (ECONOMY_MODULE, IMPORT_READ_ITEM_BASE_COST, &[I; 2]),
    (ECONOMY_MODULE, IMPORT_REQUEST_TRADE, &[I; 2]),
    (ECONOMY_MODULE, IMPORT_ADJUST_STORE_STOCK, &[I; 4]),
    (WORLD_MODULE, IMPORT_READ_CAMPAIGN_CLOCK, &[I; 1]),
    (WORLD_MODULE, IMPORT_READ_CURRENT_LOCATION, &[I; 2]),
    (WORLD_MODULE, IMPORT_FIND_OBJECT, &[I; 3]),
    (WORLD_MODULE, IMPORT_READ_JOURNAL_STAGE, &[I; 2]),
    (WORLD_MODULE, IMPORT_READ_GLOBAL_VAR, &[I; 4]),
    (WORLD_MODULE, IMPORT_ADVANCE_CAMPAIGN_CLOCK, &[I; 1]),
    (WORLD_MODULE, IMPORT_SET_JOURNAL_STAGE, &[I; 3]),
    (WORLD_MODULE, IMPORT_SPAWN_ENCOUNTER, &[I; 3]),
    (WORLD_MODULE, IMPORT_DESPAWN_MOD_ENTITY, &[I; 1]),
];

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    tables(linker)?;
    economy(linker)?;
    world(linker)
}

/// The number that a guest gets for an error of a table.
fn number_of(error: TableError) -> i32 {
    match error {
        TableError::Unknown | TableError::Key | TableError::Value => SIM_ERR_INVALID_CMD,
        TableError::Full => SIM_ERR_LIMIT,
        TableError::ReadOnly => SIM_ERR_PERMISSION,
    }
}

/// `answer` for a function that also pays for each row that it read. `run` gives the result and
/// the number of rows.
pub(crate) fn answer_rows(
    caller: &mut C<'_>,
    run: impl FnOnce(&mut C<'_>) -> Result<(i32, usize), i32>,
) -> wasmtime::Result<i32> {
    consume_host_fuel(caller, FUEL_READ)?;
    let (status, rows) = run(caller).unwrap_or_else(|error| (error, 0));
    consume_host_fuel(caller, rows as u64 * FUEL_ROW)?;
    Ok(status)
}

/// Writes `bytes` with `written` rows into the memory of a guest, for `answer_rows`. `read` rows
/// cost their fuel also when the memory has no room for them, because the host has read them.
pub(crate) fn put_rows(
    caller: &mut C<'_>,
    out: i32,
    bytes: &[u8],
    (written, read): (usize, usize),
) -> (i32, usize) {
    let status = write(caller, out, bytes.len() as i32, bytes);
    (status.map_or_else(|why| why, |_| written as i32), read)
}

fn tables(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_TABLE_GET,
        |mut caller: C<'_>, table: i32, key: i32, key_len: i32, out: i32, cap: i32| {
            answer(&mut caller, FUEL_FIND, |caller| {
                let key = read(caller, key, key_len, MOST_KEY_BYTES)?;
                let value = with_cx(caller, |cx| -> Result<_, i32> {
                    let table = cx.table(table as u32).map_err(number_of)?;
                    let value = table.get(&key).ok_or(SIM_ERR_NOT_FOUND)?;
                    Ok(value.to_vec())
                })
                .ok_or(SIM_ERR_UNAVAILABLE)??;
                write(caller, out, cap, &value)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_TABLE_SET,
        |mut caller: C<'_>, table: i32, key: i32, key_len: i32, value: i32, len: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let key = read(caller, key, key_len, MOST_KEY_BYTES)?;
                let value = read(caller, value, len, usize::from(MOST_TABLE_VALUE_BYTES))?;
                with_cx(caller, |cx| cx.table_set(table as u32, &key, &value))
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .map_err(number_of)?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_TABLE_REMOVE,
        |mut caller: C<'_>, table: i32, key: i32, key_len: i32| {
            answer(&mut caller, FUEL_CHANGE, |caller| {
                let key = read(caller, key, key_len, MOST_KEY_BYTES)?;
                let was_there = with_cx(caller, |cx| cx.table_remove(table as u32, &key))
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .map_err(number_of)?;
                Ok(i32::from(was_there))
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_TABLE_LEN,
        |mut caller: C<'_>, table: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let rows = with_cx(caller, |cx| cx.table(table as u32).map(|table| table.len()))
                    .ok_or(SIM_ERR_UNAVAILABLE)?
                    .map_err(number_of)?;
                Ok(rows as i32)
            })
        },
    )?;
    linker.func_wrap(
        STORE_MODULE,
        IMPORT_TABLE_SCAN,
        |mut caller: C<'_>,
         table: i32,
         start: i32,
         start_len: i32,
         out: i32,
         cap: i32,
         max_rows: i32| {
            answer_rows(&mut caller, |caller| {
                let start = read(caller, start, start_len, MOST_KEY_BYTES)?;
                let cap = usize::try_from(cap).map_err(|_| SIM_ERR_INVALID_PTR)?;
                let most = usize::try_from(max_rows).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let (bytes, rows, is_cut) = with_cx(caller, |cx| -> Result<_, i32> {
                    let table = cx.table(table as u32).map_err(number_of)?;
                    let (mut bytes, mut rows) = (Vec::new(), 0);
                    for (key, value) in table.from(&start).take(most) {
                        let len = mod_abi::campaign::ROW_HEAD + key.len() + value.len();
                        if bytes.len() + len > cap {
                            return Ok((bytes, rows, true));
                        }
                        bytes.extend((key.len() as u16).to_le_bytes());
                        bytes.extend((value.len() as u16).to_le_bytes());
                        bytes.extend(key);
                        bytes.extend(value);
                        rows += 1;
                    }
                    Ok((bytes, rows, false))
                })
                .ok_or(SIM_ERR_UNAVAILABLE)??;
                // Without this a mod could not tell a row that is too long from the table's end.
                if rows == 0 && is_cut {
                    return Err(SIM_ERR_LIMIT);
                }
                Ok(put_rows(caller, out, &bytes, (rows, rows)))
            })
        },
    )?;
    Ok(())
}

/// What `read` finds in the campaign.
pub(crate) fn campaign<R>(
    caller: &mut C<'_>,
    read: impl FnOnce(&dyn Campaign) -> R,
) -> Result<R, i32> {
    with_cx(caller, |cx| cx.campaign().map(read).ok())
        .flatten()
        .ok_or(SIM_ERR_UNAVAILABLE)
}

/// Asks the host for a change.
pub(crate) fn ask(caller: &mut C<'_>, request: Request) -> Result<i32, i32> {
    with_cx(caller, |cx| {
        let read_only = cx.is_read_only();
        // A hook that cannot see the campaign cannot change it either.
        cx.campaign().map_err(|_| SIM_ERR_UNAVAILABLE)?;
        if cx.is_paused() {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        cx.request(request).map_err(|_| refused(read_only))
    })
    .ok_or(SIM_ERR_UNAVAILABLE)??;
    Ok(0)
}

pub(crate) fn owner(kind: i32, which: i64) -> Result<Owner, i32> {
    let owner = mod_abi::campaign::Owner::of_numbers(kind as u32, which as u64);
    owner.map(Owner::from).ok_or(SIM_ERR_INVALID_CMD)
}

/// A name in lower case letters, which is how the game's data has them.
fn name(caller: &mut C<'_>, ptr: i32, len: i32) -> Result<String, i32> {
    Ok(text(caller, ptr, len, MOST_NAME_BYTES)?.to_ascii_lowercase())
}

/// Writes the rows of `stacks` after the first `skip`, at most `most`. Gives how many it wrote,
/// and how many it had to read.
fn put_items(
    caller: &mut C<'_>,
    stacks: &[Stack],
    skip: i32,
    out: i32,
    most: i32,
) -> Result<(i32, usize), i32> {
    let skip = usize::try_from(skip).map_err(|_| SIM_ERR_INVALID_CMD)?;
    let most = usize::try_from(most).map_err(|_| SIM_ERR_INVALID_CMD)?;
    let mut bytes = Vec::new();
    for stack in stacks.iter().skip(skip).take(most) {
        let row = ItemRow {
            template: Name::new(&stack.template).unwrap_or(Name::EMPTY),
            count: stack.count,
            flags: if stack.is_endless {
                ItemRow::ENDLESS
            } else {
                0
            },
        };
        bytes.extend(row.to_bytes());
    }
    let rows = (bytes.len() / ItemRow::BYTES, stacks.len());
    Ok(put_rows(caller, out, &bytes, rows))
}

fn economy(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        ECONOMY_MODULE,
        IMPORT_READ_PURSE,
        |mut caller: C<'_>, kind: i32, which: i64, currency: i64, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let purse = PurseId {
                    owner: owner(kind, which)?,
                    currency: InternId(currency as u64),
                };
                let money = campaign(caller, |campaign| campaign.money(purse))?;
                write(caller, out, 8, &money.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        ECONOMY_MODULE,
        IMPORT_QUERY_INVENTORY,
        |mut caller: C<'_>, kind: i32, which: i64, skip: i32, out: i32, most: i32| {
            answer_rows(&mut caller, |caller| {
                let owner = owner(kind, which)?;
                let stacks = campaign(caller, |campaign| campaign.items(owner))?;
                put_items(caller, &stacks, skip, out, most)
            })
        },
    )?;
    linker.func_wrap(
        ECONOMY_MODULE,
        IMPORT_READ_STORE_STOCK,
        |mut caller: C<'_>, store: i32, skip: i32, out: i32, most: i32| {
            answer_rows(&mut caller, |caller| {
                let store = Owner::Holder(SimId(store as u32));
                let stacks = campaign(caller, |campaign| campaign.items(store))?;
                put_items(caller, &stacks, skip, out, most)
            })
        },
    )?;
    linker.func_wrap(
        ECONOMY_MODULE,
        IMPORT_READ_ITEM_BASE_COST,
        |mut caller: C<'_>, template: i32, len: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let template = name(caller, template, len)?;
                let cost = campaign(caller, |campaign| campaign.cost(&template))?;
                Ok(i32::try_from(cost.ok_or(SIM_ERR_NOT_FOUND)?).unwrap_or(i32::MAX))
            })
        },
    )?;
    linker.func_wrap(
        ECONOMY_MODULE,
        IMPORT_REQUEST_TRADE,
        |mut caller: C<'_>, trade: i32, len: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let bytes = read(caller, trade, len, MOST_TRADE_BYTES)?;
                let (number, actor) = trade_head(&bytes).ok_or(SIM_ERR_INVALID_CMD)?;
                let legs = trade_legs(&bytes).map(|leg| Leg::of_mod(&leg?));
                let legs = legs
                    .collect::<Option<Vec<_>>>()
                    .ok_or(SIM_ERR_INVALID_CMD)?;
                let actor = SimId(actor);
                ask(
                    caller,
                    Request::Trade(Trade {
                        number,
                        actor,
                        legs,
                    }),
                )
            })
        },
    )?;
    linker.func_wrap(
        ECONOMY_MODULE,
        IMPORT_ADJUST_STORE_STOCK,
        |mut caller: C<'_>, store: i32, template: i32, len: i32, change: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let template = name(caller, template, len)?;
                let store = SimId(store as u32);
                let request = Request::Stock {
                    store,
                    template,
                    change,
                };
                ask(caller, request)
            })
        },
    )?;
    Ok(())
}

fn world(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_READ_CAMPAIGN_CLOCK,
        |mut caller: C<'_>, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let clock =
                    with_cx(caller, |cx| cx.moment().campaign_ms).ok_or(SIM_ERR_UNAVAILABLE)?;
                write(caller, out, 8, &clock.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_READ_CURRENT_LOCATION,
        |mut caller: C<'_>, who: i32, out: i32| {
            answer(&mut caller, FUEL_FIND, |caller| {
                let who = SimId(who as u32);
                let at = campaign(caller, |campaign| campaign.whereabouts(who))?
                    .ok_or(SIM_ERR_NOT_FOUND)?;
                let place = Place {
                    module: Name::new(&at.module).unwrap_or(Name::EMPTY),
                    cell: at.cell.0,
                    at_m: at.at_m,
                };
                write(caller, out, Place::BYTES as i32, &place.to_bytes())?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_FIND_OBJECT,
        |mut caller: C<'_>, tag: i32, len: i32, nth: i32| {
            answer(&mut caller, FUEL_FIND, |caller| {
                let tag = name(caller, tag, len)?;
                let found = campaign(caller, |campaign| campaign.find(&tag, nth as u32))?;
                let found = found.ok_or(SIM_ERR_NOT_FOUND)?;
                i32::try_from(found.0).map_err(|_| SIM_ERR_NOT_FOUND)
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_READ_JOURNAL_STAGE,
        |mut caller: C<'_>, quest: i32, len: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let quest = name(caller, quest, len)?;
                let stage = campaign(caller, |campaign| campaign.quest(&quest))?;
                Ok(i32::try_from(stage.ok_or(SIM_ERR_NOT_FOUND)?).unwrap_or(i32::MAX))
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_READ_GLOBAL_VAR,
        |mut caller: C<'_>, variable: i32, len: i32, out: i32, cap: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let variable = name(caller, variable, len)?;
                let value = campaign(caller, |campaign| campaign.global(&variable))?;
                let value = encoded(&value.ok_or(SIM_ERR_NOT_FOUND)?)?;
                write(caller, out, cap, &value)
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_ADVANCE_CAMPAIGN_CLOCK,
        |mut caller: C<'_>, seconds: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let seconds = seconds as u32;
                ask(caller, Request::SkipTime { seconds })
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_SET_JOURNAL_STAGE,
        |mut caller: C<'_>, quest: i32, len: i32, stage: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let quest = name(caller, quest, len)?;
                let stage = stage as u32;
                ask(caller, Request::Quest { quest, stage })
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_SPAWN_ENCOUNTER,
        |mut caller: C<'_>, encounter: i32, len: i32, near: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let name = name(caller, encounter, len)?;
                let near = SimId(near as u32);
                ask(caller, Request::Encounter { name, near })
            })
        },
    )?;
    linker.func_wrap(
        WORLD_MODULE,
        IMPORT_DESPAWN_MOD_ENTITY,
        |mut caller: C<'_>, creature: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let creature = SimId(creature as u32);
                ask(caller, Request::Despawn { creature })
            })
        },
    )?;
    Ok(())
}
