//! The functions of campaign tables, of `kjk.economy@1`, of `kjk.world@1`, of `kjk.vehicle@1`
//! and of `kjk.space@1` for scripts. They have the same names as for WASM modules
//! (`mod_abi::campaign`, `mod_abi::vehicle`, `mod_abi::space`).
//!
//! An owner is a number for a character or a thing, `"party"`, `"world"`, `"group:2"` or
//! `"faction:exchange"`. The values of tables are texts or bytes ([`Binary`]). A key is a number or a text, as the
//! table declares it. What does not exist is `()`.

use rhai::{Array, Dynamic, Engine, EvalAltResult, Map};
use sim_core::campaign::{CREDITS, Campaign, Good, Leg, Owner, PurseId, Request, Trade};
use sim_core::cold_cx::canon_f32;
use sim_core::craft::{
    Camp, CraftRequest, Crafts, Journey, NewCraft, NewObject, PilotOrder, Stat, contact_level,
    craft_state, hook_number, part_state, seat_state, under_way,
};
use sim_core::hooks::NO_ID;
use sim_core::tables::Table;
use sim_core::{InternId, SimId, UniverseId};

use crate::binary::Binary;
use crate::bridge::{
    charge, kv_to_dynamic, require_cap, rhai_err, u32_arg, with_cx_mut, with_cx_ref,
};
use crate::limits::MAX_ARRAY_SIZE;
use crate::module::ScriptCaps;

pub(crate) type Answer<T> = Result<T, Box<EvalAltResult>>;

fn require_tables(fn_name: &str) -> Answer<()> {
    require_cap(
        |caps| caps.tables,
        fn_name,
        mod_abi::interop::STORE_CAPABILITY,
    )
}

fn require_economy(fn_name: &str) -> Answer<()> {
    require_cap(
        |caps| caps.economy,
        fn_name,
        mod_abi::campaign::ECONOMY_CAPABILITY,
    )
}

fn require_world(fn_name: &str) -> Answer<()> {
    require_cap(
        |caps| caps.world,
        fn_name,
        mod_abi::campaign::WORLD_CAPABILITY,
    )
}

fn require_vehicle(fn_name: &str) -> Answer<()> {
    require_cap(
        |caps| caps.vehicle,
        fn_name,
        mod_abi::vehicle::VEHICLE_CAPABILITY,
    )
}

fn require_space(fn_name: &str) -> Answer<()> {
    require_cap(|caps| caps.space, fn_name, mod_abi::space::SPACE_CAPABILITY)
}

/// Gives only the capability-permitted functions to a script engine.
pub(crate) fn register(engine: &mut Engine, caps: ScriptCaps) {
    if caps.tables {
        engine.register_fn("table_get", table_get);
        engine.register_fn("table_get_binary", table_get_binary);
        engine.register_fn("table_set", table_set);
        engine.register_fn("table_remove", table_remove);
        engine.register_fn("table_len", table_len);
        engine.register_fn("table_scan", |name: &str, start: Dynamic, most: i64| {
            require_tables("table_scan")?;
            table_scan(name, &start, most, |value| Ok(text(value)))
        });
        engine.register_fn(
            "table_scan_binary",
            |name: &str, start: Dynamic, most: i64| {
                require_tables("table_scan_binary")?;
                table_scan(name, &start, most, binary)
            },
        );
    }

    if caps.economy {
        engine.register_fn("read_purse", read_purse);
        engine.register_fn("query_inventory", query_inventory);
        engine.register_fn("read_store_stock", |store: i64| {
            require_economy("read_store_stock")?;
            query_inventory(Dynamic::from(store))
        });
        engine.register_fn("read_item_base_cost", |item: &str| {
            require_economy("read_item_base_cost")?;
            let cost = campaign(|campaign| campaign.cost(&item.to_ascii_lowercase()))?;
            Answer::Ok(maybe(cost))
        });
        engine.register_fn("request_trade", request_trade);
        engine.register_fn(
            "adjust_store_stock",
            |store: i64, item: &str, change: i64| {
                require_economy("adjust_store_stock")?;
                ask(Request::Stock {
                    store: SimId(u32_arg(store, "store")?),
                    template: item.to_ascii_lowercase(),
                    change: i32::try_from(change)
                        .map_err(|_| rhai_err("the change is too large"))?,
                })
            },
        );
    }

    if caps.world {
        engine.register_fn("read_campaign_clock", || {
            require_world("read_campaign_clock")?;
            with_cx_ref(|cx| cx.moment().campaign_ms as i64)
        });
        engine.register_fn("read_current_location", read_current_location);
        engine.register_fn("find_object", |tag: &str| find_object(tag, 0));
        engine.register_fn("find_object", find_object);
        engine.register_fn("read_journal_stage", |quest: &str| {
            require_world("read_journal_stage")?;
            let stage = campaign(|campaign| campaign.quest(&quest.to_ascii_lowercase()))?;
            Answer::Ok(maybe(stage))
        });
        engine.register_fn("read_global_var", |name: &str| {
            require_world("read_global_var")?;
            let value = campaign(|campaign| campaign.global(&name.to_ascii_lowercase()))?;
            Answer::Ok(value.as_ref().map_or(Dynamic::UNIT, kv_to_dynamic))
        });
        engine.register_fn("advance_campaign_clock", |seconds: i64| {
            require_world("advance_campaign_clock")?;
            let seconds = u32_arg(seconds, "seconds")?;
            ask(Request::SkipTime { seconds })
        });
        engine.register_fn("set_journal_stage", |quest: &str, stage: i64| {
            require_world("set_journal_stage")?;
            ask(Request::Quest {
                quest: quest.to_ascii_lowercase(),
                stage: u32_arg(stage, "stage")?,
            })
        });
        engine.register_fn("spawn_encounter", |name: &str, near: i64| {
            require_world("spawn_encounter")?;
            ask(Request::Encounter {
                name: name.to_ascii_lowercase(),
                near: SimId(u32_arg(near, "near")?),
            })
        });
        engine.register_fn("despawn_mod_entity", |creature: i64| {
            require_world("despawn_mod_entity")?;
            let creature = SimId(u32_arg(creature, "creature")?);
            ask(Request::Despawn { creature })
        });
    }

    if caps.vehicle {
        engine.register_fn("list_crafts", || list_crafts(0));
        engine.register_fn("list_crafts", list_crafts);
        engine.register_fn("read_craft", read_craft);
        engine.register_fn("read_craft_cargo", read_craft_cargo);
        engine.register_fn("read_craft_parts", read_craft_parts);
        engine.register_fn("read_craft_seats", read_craft_seats);
        engine.register_fn("read_craft_contacts", read_craft_contacts);
        engine.register_fn("change_craft_stat", change_craft_stat);
        register_vehicles(engine);
    }

    if caps.space {
        engine.register_fn("read_ship", read_ship);
        engine.register_fn("start_travel", |craft: i64, how: &str| {
            start_travel(craft, how, "")
        });
        engine.register_fn("start_travel", start_travel);
        engine.register_fn("create_object", create_object);
    }
}

/// The functions that change vehicles, create them and dock or seat them (`kjk.vehicle@1`).
fn register_vehicles(engine: &mut Engine) {
    engine.register_fn("change_craft_hull", |craft: i64, points: i64| {
        require_vehicle("change_craft_hull")?;
        let craft = craft_arg(craft)?;
        let points = i32::try_from(points).map_err(|_| rhai_err("the change is too large"))?;
        request(CraftRequest::Hull { craft, points })
    });
    engine.register_fn(
        "set_craft_part",
        |craft: i64, hardpoint: &str, integrity: i64| {
            require_vehicle("set_craft_part")?;
            request(CraftRequest::Part {
                craft: craft_arg(craft)?,
                hardpoint: named(hardpoint),
                integrity: u32_arg(integrity, "integrity")?,
            })
        },
    );
    engine.register_fn(
        "switch_craft_part",
        |craft: i64, hardpoint: &str, is_on: bool| {
            require_vehicle("switch_craft_part")?;
            request(CraftRequest::Switch {
                craft: craft_arg(craft)?,
                hardpoint: named(hardpoint),
                is_on,
            })
        },
    );
    engine.register_fn(
        "refit_craft_part",
        |craft: i64, hardpoint: &str, part: &str| {
            require_vehicle("refit_craft_part")?;
            request(CraftRequest::Refit {
                craft: craft_arg(craft)?,
                hardpoint: named(hardpoint),
                part: named(part),
            })
        },
    );
    engine.register_fn(
        "set_craft_pilot",
        |craft: i64, pilot: &str, faction: Dynamic| {
            require_vehicle("set_craft_pilot")?;
            request(CraftRequest::Pilot {
                craft: craft_arg(craft)?,
                pilot: named(pilot),
                camp: camp(&faction)?,
            })
        },
    );
    engine.register_fn(
        "send_craft",
        |craft: i64, name: &str, places: rhai::Array| send_craft(craft, name, &places),
    );
    engine.register_fn("order_craft", |craft: i64, name: &str| {
        order_craft(craft, name, None, None)
    });
    engine.register_fn("order_craft", |craft: i64, name: &str, target: i64| {
        order_craft(craft, name, Some(craft_arg(target)?), None)
    });
    engine.register_fn(
        "order_craft",
        |craft: i64, name: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
            let at = [number(&x, "x")?, number(&y, "y")?, number(&z, "z")?];
            order_craft(craft, name, None, Some(at))
        },
    );
    engine.register_fn("create_craft", create_craft);
    engine.register_fn("remove_craft", |craft: i64| {
        require_vehicle("remove_craft")?;
        let craft = craft_arg(craft)?;
        request(CraftRequest::Remove { craft })
    });
    engine.register_fn("seat_character", |who: i64, craft: i64, seat: &str| {
        require_vehicle("seat_character")?;
        request(CraftRequest::Seat {
            craft: craft_arg(craft)?,
            who: SimId(u32_arg(who, "who")?),
            seat: named(seat),
        })
    });
    engine.register_fn("unseat_character", |who: i64| {
        require_vehicle("unseat_character")?;
        let who = SimId(u32_arg(who, "who")?);
        request(CraftRequest::Unseat { who })
    });
    engine.register_fn("set_crew_skill", |craft: i64, seat: &str, skill: i64| {
        require_vehicle("set_crew_skill")?;
        request(CraftRequest::crew_skill(craft_arg(craft)?, named(seat), skill).map_err(rhai_err)?)
    });
    engine.register_fn(
        "set_craft_gunner",
        |craft: i64, seat: &str, gunner: &str| {
            require_vehicle("set_craft_gunner")?;
            request(CraftRequest::Gunner {
                craft: craft_arg(craft)?,
                seat: named(seat),
                gunner: named(gunner),
            })
        },
    );
    engine.register_fn(
        "lock_craft_seat",
        |craft: i64, seat: &str, is_locked: bool| {
            require_vehicle("lock_craft_seat")?;
            request(CraftRequest::SeatLock {
                craft: craft_arg(craft)?,
                seat: named(seat),
                shut: is_locked,
            })
        },
    );
    engine.register_fn("set_craft_cargo", |craft: i64, kg: i64| {
        require_vehicle("set_craft_cargo")?;
        request(CraftRequest::cargo(craft_arg(craft)?, kg).map_err(rhai_err)?)
    });
    engine.register_fn("dock_craft", |craft: i64| {
        require_vehicle("dock_craft")?;
        let craft = craft_arg(craft)?;
        request(CraftRequest::Dock { craft })
    });
    engine.register_fn("undock_craft", |craft: i64| {
        require_vehicle("undock_craft")?;
        let craft = craft_arg(craft)?;
        request(CraftRequest::Undock { craft })
    });
}

pub(crate) fn maybe(number: Option<u32>) -> Dynamic {
    number.map_or(Dynamic::UNIT, |number| Dynamic::from(i64::from(number)))
}

/// What `read` finds in the campaign.
pub(crate) fn campaign<R>(read: impl FnOnce(&dyn Campaign) -> R) -> Answer<R> {
    with_cx_ref(|cx| cx.campaign().map(read))?.map_err(rhai_err)
}

pub(crate) fn ask(request: Request) -> Answer<()> {
    with_cx_mut(|cx| {
        // A hook that cannot see the campaign cannot change it either.
        cx.campaign()?;
        cx.request(request)
    })?
    .map_err(rhai_err)
}

/// The bytes of a key: a number with its highest byte first, or a text.
fn key_of(key: &Dynamic) -> Answer<Vec<u8>> {
    if let Ok(number) = key.as_int() {
        return Ok((number as u64).to_be_bytes().to_vec());
    }
    match key.read_lock::<rhai::ImmutableString>() {
        Some(text) => Ok(text.as_bytes().to_vec()),
        None => Err(rhai_err("a table's key is a whole number or a text")),
    }
}

fn number_of(table: &str) -> u32 {
    mod_abi::interop::method(table)
}

fn table<R>(name: &str, read: impl FnOnce(&Table) -> R) -> Answer<R> {
    with_cx_ref(|cx| cx.table(number_of(name)).map(read))?.map_err(|error| wrong(name, error))
}

fn wrong(table: &str, error: sim_core::tables::TableError) -> Box<EvalAltResult> {
    rhai_err(format!("the table {table:?}: {error}"))
}

fn text(bytes: &[u8]) -> Dynamic {
    Dynamic::from(String::from_utf8_lossy(bytes).into_owned())
}

fn binary(bytes: &[u8]) -> Answer<Dynamic> {
    Binary::paid(bytes).map(Dynamic::from)
}

fn table_get_binary(name: &str, key: Dynamic) -> Answer<Dynamic> {
    require_tables("table_get_binary")?;
    let key = key_of(&key)?;
    let value = table(name, |table| table.get(&key).map(binary))?;
    value.unwrap_or(Ok(Dynamic::UNIT))
}

fn table_get(name: &str, key: Dynamic) -> Answer<Dynamic> {
    require_tables("table_get")?;
    let key = key_of(&key)?;
    table(name, |table| table.get(&key).map_or(Dynamic::UNIT, text))
}

fn table_set(name: &str, key: Dynamic, value: Dynamic) -> Answer<()> {
    require_tables("table_set")?;
    let key = key_of(&key)?;
    let set = |value: &[u8]| with_cx_mut(|cx| cx.table_set(number_of(name), &key, value));
    Binary::read(&value, set)
        .ok_or_else(|| rhai_err("the value of a row is a text or a `binary`"))??
        .map_err(|error| wrong(name, error))
}

fn table_remove(name: &str, key: Dynamic) -> Answer<bool> {
    require_tables("table_remove")?;
    let key = key_of(&key)?;
    with_cx_mut(|cx| cx.table_remove(number_of(name), &key))?.map_err(|error| wrong(name, error))
}

fn table_len(name: &str) -> Answer<i64> {
    require_tables("table_len")?;
    table(name, |table| i64::from(table.len()))
}

/// The rows from `start` on, at most `most`, as maps with `key` and `value`. `shown` makes the
/// value for the script.
fn table_scan(
    name: &str,
    start: &Dynamic,
    most: i64,
    shown: impl Fn(&[u8]) -> Answer<Dynamic>,
) -> Answer<Array> {
    let is_number = start.is_int();
    let start = key_of(start)?;
    let most = usize::try_from(most).unwrap_or(0).min(MAX_ARRAY_SIZE);
    let rows: Answer<Array> = table(name, |table| {
        let rows = table.from(&start).take(most).map(|(key, value)| {
            let number = <[u8; 8]>::try_from(key).ok().filter(|_| is_number);
            let key = number.map_or_else(
                || text(key),
                |key| Dynamic::from(u64::from_be_bytes(key) as i64),
            );
            let row = [("key".into(), key), ("value".into(), shown(value)?)];
            Ok(Dynamic::from_map(Map::from(row)))
        });
        rows.collect()
    })?;
    paid(rows?)
}

/// `rows` for a script, which pays for each field of them.
pub(crate) fn paid(rows: Array) -> Answer<Array> {
    charge(rows.iter().map(fields_of).sum())?;
    Ok(rows)
}

fn fields_of(row: &Dynamic) -> usize {
    row.read_lock::<Map>().map_or(1, |row| row.len())
}

pub(crate) fn owner_of(owner: &Dynamic) -> Answer<Owner> {
    if let Ok(id) = owner.as_int() {
        return Ok(Owner::Holder(SimId(u32_arg(id, "an owner")?)));
    }
    let name = owner.read_lock::<rhai::ImmutableString>();
    let found = name.as_ref().and_then(|name| match name.split_once(':') {
        None if name.as_str() == "party" => Some(Owner::Group(0)),
        None if name.as_str() == "world" => Some(Owner::World),
        Some(("group", group)) => group.parse().ok().map(Owner::Group),
        Some(("faction", faction)) => Some(Owner::Faction(InternId::of(faction))),
        Some(("character", permanent)) => {
            let permanent = permanent.parse().ok().map(UniverseId);
            permanent.map(Owner::Character)
        }
        _ => None,
    });
    found.ok_or_else(|| {
        rhai_err(
            "an owner is the number of a character or a thing, \"party\", \"world\", \"group:<number>\", \"faction:<name>\" or \"character:<permanent number>\"",
        )
    })
}

fn read_purse(owner: Dynamic, currency: &str) -> Answer<i64> {
    require_economy("read_purse")?;
    let purse = PurseId {
        owner: owner_of(&owner)?,
        currency: InternId::of(currency),
    };
    campaign(|campaign| campaign.money(purse))
}

/// What an owner has, as maps with `item`, `count` and `endless`.
fn query_inventory(owner: Dynamic) -> Answer<Array> {
    require_economy("query_inventory")?;
    let owner = owner_of(&owner)?;
    let stacks = campaign(|campaign| campaign.items(owner))?;
    let rows = stacks.into_iter().take(MAX_ARRAY_SIZE).map(|stack| {
        let row = [
            ("item".into(), Dynamic::from(stack.template)),
            ("count".into(), Dynamic::from(i64::from(stack.count))),
            ("endless".into(), Dynamic::from(stack.is_endless)),
        ];
        Dynamic::from_map(Map::from(row))
    });
    paid(rows.collect())
}

/// One part of a trade: `from` and `to`, and either `credits`, or `money` with `currency`, or
/// `item` with `count`.
fn leg_of(part: &Dynamic) -> Answer<Leg> {
    let map = part.read_lock::<Map>();
    let map = map.ok_or_else(|| {
        rhai_err("a part of a trade is a map such as #{from: buyer, to: store, credits: 50}")
    })?;
    let known = [
        "from", "to", "credits", "money", "currency", "item", "count",
    ];
    if let Some(name) = map.keys().find(|name| !known.contains(&name.as_str())) {
        return Err(rhai_err(format!(
            "a part of a trade has no {name:?}. It has \"from\", \"to\", \"credits\", \"money\", \"currency\", \"item\" and \"count\""
        )));
    }
    let owner = |name: &str| map.get(name).map(owner_of).transpose();
    let number = |name: &str| {
        let value = map.get(name).map(|value| value.as_int());
        let value = value
            .transpose()
            .map_err(|_| rhai_err(format!("{name:?} is a whole number")))?;
        value.map(|value| u32_arg(value, name)).transpose()
    };
    let word = |name: &str| {
        let value = map.get(name)?.read_lock::<rhai::ImmutableString>()?;
        Some(value.to_ascii_lowercase())
    };
    let good = match (number("credits")?, number("money")?, word("item")) {
        (Some(amount), None, None) => Good::Money {
            currency: InternId::of(CREDITS),
            amount,
        },
        (None, Some(amount), None) => Good::Money {
            currency: InternId::of(&word("currency").ok_or_else(|| {
                rhai_err("a part of a trade with \"money\" also needs \"currency\"")
            })?),
            amount,
        },
        (None, None, Some(template)) => Good::Items {
            template,
            count: u16::try_from(number("count")?.unwrap_or(1))
                .map_err(|_| rhai_err("a part of a trade moves at most 65535 items"))?,
        },
        _ => {
            return Err(rhai_err(
                "a part of a trade has one of \"credits\", \"money\" and \"item\"",
            ));
        }
    };
    Ok(Leg {
        from: owner("from")?,
        to: owner("to")?,
        good,
    })
}

fn request_trade(number: i64, actor: i64, parts: Array) -> Answer<()> {
    require_economy("request_trade")?;
    let legs = parts.iter().map(leg_of).collect::<Answer<Vec<_>>>()?;
    ask(Request::Trade(Trade {
        number: u32_arg(number, "the number of a trade")?,
        actor: SimId(u32_arg(actor, "actor")?),
        legs,
    }))
}

/// Where a character is, as a map with `module_tag`, `cell`, `x`, `y` and `z`.
fn read_current_location(who: i64) -> Answer<Dynamic> {
    require_world("read_current_location")?;
    let who = SimId(u32_arg(who, "who")?);
    let Some(at) = campaign(|campaign| campaign.whereabouts(who))? else {
        return Ok(Dynamic::UNIT);
    };
    let [x, y, z] = at
        .at_m
        .map(|value| Dynamic::from(f32::from_bits(canon_f32(value))));
    let place = [
        // `module` is a word of the script language, so a field cannot have that name.
        ("module_tag".into(), Dynamic::from(at.module)),
        ("cell".into(), Dynamic::from(i64::from(at.cell.0))),
        ("x".into(), x),
        ("y".into(), y),
        ("z".into(), z),
    ];
    Ok(Dynamic::from_map(Map::from(place)))
}

fn find_object(tag: &str, nth: i64) -> Answer<Dynamic> {
    require_world("find_object")?;
    let nth = u32_arg(nth, "nth")?;
    let found = campaign(|campaign| campaign.find(&tag.to_ascii_lowercase(), nth))?;
    Ok(maybe(found.map(|id| id.0)))
}

/// What `read` finds of the vehicles.
fn crafts<R>(read: impl FnOnce(&dyn Crafts) -> R) -> Answer<R> {
    let found = campaign(|campaign| campaign.crafts().map(read))?;
    found.ok_or_else(|| rhai_err("this function of the script cannot see the vehicles"))
}

fn craft_arg(craft: i64) -> Answer<SimId> {
    Ok(SimId(u32_arg(craft, "craft")?))
}

/// A map of a script. All of its values are made with the functions below.
pub(crate) fn row<const N: usize>(fields: [(&str, Dynamic); N]) -> Dynamic {
    Dynamic::from_map(fields.map(|(name, value)| (name.into(), value)).into())
}

pub(crate) fn whole(number: impl Into<i64>) -> Dynamic {
    Dynamic::from(number.into())
}

pub(crate) fn decimal(number: f32) -> Dynamic {
    Dynamic::from(f32::from_bits(canon_f32(number)))
}

/// The number of a character or a thing, or nothing.
fn id_or_unit(id: u32) -> Dynamic {
    maybe(Some(id).filter(|id| *id != NO_ID))
}

/// The name that `number` stands for, or nothing.
fn name_or_unit(crafts: &dyn Crafts, number: u64) -> Dynamic {
    crafts.name(number).map_or(Dynamic::UNIT, Dynamic::from)
}

pub(crate) fn has(state: u32, bit: u32) -> Dynamic {
    Dynamic::from(state & bit != 0)
}

/// The numbers of the vehicles that are higher than `after`, by rising number.
fn list_crafts(after: i64) -> Answer<Array> {
    require_vehicle("list_crafts")?;
    let after = u32_arg(after, "after")?;
    let ids = crafts(|crafts| crafts.list(after, MAX_ARRAY_SIZE))?;
    charge(ids.len())?;
    Ok(ids.into_iter().map(|id| whole(id.0)).collect())
}

fn read_craft(craft: i64) -> Answer<Dynamic> {
    require_vehicle("read_craft")?;
    let craft = craft_arg(craft)?;
    let read = crafts(|crafts| {
        let Some(facts) = crafts.craft(craft) else {
            return Dynamic::UNIT;
        };
        let state = facts.state;
        let shield: Array = facts.shield.iter().map(|points| whole(*points)).collect();
        row([
            ("vehicle", name_or_unit(crafts, facts.vehicle)),
            ("cell", whole(facts.cell)),
            ("is_out", has(state, craft_state::OUT)),
            ("is_party", has(state, craft_state::PARTY)),
            ("is_steered", has(state, craft_state::STEERED)),
            ("is_grounded", has(state, craft_state::GROUNDED)),
            ("is_docked", has(state, craft_state::DOCKED)),
            ("travels", has(state, craft_state::TRAVELS)),
            ("in_space", has(state, craft_state::IN_SPACE)),
            ("is_object", has(state, craft_state::OBJECT)),
            ("pilot", id_or_unit(facts.pilot)),
            ("faction", id_or_unit(facts.faction)),
            ("target", id_or_unit(facts.target)),
            ("x", decimal(facts.at[0])),
            ("y", decimal(facts.at[1])),
            ("z", decimal(facts.at[2])),
            ("vel_x", decimal(facts.vel[0])),
            ("vel_y", decimal(facts.vel[1])),
            ("vel_z", decimal(facts.vel[2])),
            ("hull", whole(facts.hull)),
            ("hull_most", whole(facts.hull_most)),
            ("shield", Dynamic::from_array(shield)),
            ("shield_most", whole(facts.shield_most)),
            ("sides", whole(facts.sides)),
            ("sensors_m", decimal(facts.sensors_m)),
            ("signature", decimal(facts.signature)),
        ])
    })?;
    charge(fields_of(&read))?;
    Ok(read)
}

/// The mass of the cargo of a craft in kilograms, or nothing when there is no such craft.
fn read_craft_cargo(craft: i64) -> Answer<Dynamic> {
    require_vehicle("read_craft_cargo")?;
    let craft = craft_arg(craft)?;
    let kg = crafts(|crafts| crafts.cargo(craft))?;
    charge(1)?;
    Ok(kg.map_or(Dynamic::UNIT, whole))
}

/// Where a ship is in the galaxy and where it goes.
fn read_ship(craft: i64) -> Answer<Dynamic> {
    require_space("read_ship")?;
    let craft = craft_arg(craft)?;
    let read = crafts(|crafts| {
        let Some(facts) = crafts.ship(craft) else {
            return Dynamic::UNIT;
        };
        let journey = under_way::NAMES.get(facts.journey as usize);
        row([
            ("system", name_or_unit(crafts, facts.system)),
            ("near", name_or_unit(crafts, facts.near)),
            ("site", name_or_unit(crafts, facts.site)),
            ("goal", name_or_unit(crafts, facts.goal)),
            ("near_km", decimal(facts.near_km)),
            (
                "journey",
                Dynamic::from(journey.map_or("none", |name| *name).to_string()),
            ),
            ("left_ms", whole(facts.left_ms)),
        ])
    })?;
    charge(fields_of(&read))?;
    Ok(read)
}

/// `make` for each of the rows that `read` finds.
fn rows_of<T: Copy>(
    read: impl FnOnce(&dyn Crafts) -> &[T],
    make: impl Fn(&dyn Crafts, T) -> Dynamic,
) -> Answer<Array> {
    let rows: Array = crafts(|crafts| {
        let found = read(crafts).iter().take(MAX_ARRAY_SIZE);
        found.map(|item| make(crafts, *item)).collect()
    })?;
    paid(rows)
}

fn read_craft_parts(craft: i64) -> Answer<Array> {
    require_vehicle("read_craft_parts")?;
    let craft = craft_arg(craft)?;
    let make = |crafts: &dyn Crafts, part: sim_core::craft::PartFacts| {
        row([
            ("part", name_or_unit(crafts, part.part)),
            ("hardpoint", name_or_unit(crafts, part.hardpoint)),
            ("integrity", whole(part.integrity)),
            ("heat", whole(part.heat)),
            ("wait_ms", whole(part.wait_ms)),
            ("works", has(part.state, part_state::WORKS)),
            ("is_active", has(part.state, part_state::ACTIVE)),
            ("is_on", has(part.state, part_state::ON)),
            ("is_too_hot", has(part.state, part_state::TOO_HOT)),
        ])
    };
    rows_of(|crafts| crafts.parts(craft), make)
}

fn read_craft_seats(craft: i64) -> Answer<Array> {
    require_vehicle("read_craft_seats")?;
    let craft = craft_arg(craft)?;
    let make = |crafts: &dyn Crafts, seat: sim_core::craft::SeatFacts| {
        row([
            ("seat", name_or_unit(crafts, seat.seat)),
            ("occupant", id_or_unit(seat.occupant)),
            ("steers", has(seat.state, seat_state::STEERS)),
            ("is_player", has(seat.state, seat_state::PLAYER)),
            ("has_crew", has(seat.state, seat_state::CREW)),
            ("is_locked", has(seat.state, seat_state::LOCKED)),
            ("crew_skill", whole(seat.crew_skill)),
        ])
    };
    rows_of(|crafts| crafts.seats(craft), make)
}

fn read_craft_contacts(craft: i64) -> Answer<Array> {
    require_vehicle("read_craft_contacts")?;
    let craft = craft_arg(craft)?;
    let make = |crafts: &dyn Crafts, contact: sim_core::craft::ContactFacts| {
        let level = match contact.level {
            contact_level::SCANNED => "scanned",
            contact_level::IDENTIFIED => "identified",
            _ => "detected",
        };
        row([
            ("craft", whole(contact.craft)),
            ("vehicle", name_or_unit(crafts, contact.vehicle)),
            ("level", Dynamic::from(level.to_string())),
            ("age_ms", whole(contact.age_ms)),
            ("is_enemy", Dynamic::from(contact.is_enemy != 0)),
            ("x", decimal(contact.at[0])),
            ("y", decimal(contact.at[1])),
            ("z", decimal(contact.at[2])),
            ("vel_x", decimal(contact.vel[0])),
            ("vel_y", decimal(contact.vel[1])),
            ("vel_z", decimal(contact.vel[2])),
            ("strength", decimal(contact.strength)),
            ("hull", decimal(contact.hull)),
        ])
    };
    rows_of(|crafts| crafts.contacts(craft), make)
}

/// Changes the number `stat` of a craft by `thousandths` for `for_ms` milliseconds.
fn change_craft_stat(
    craft: i64,
    key: &str,
    stat: &str,
    thousandths: i64,
    for_ms: i64,
) -> Answer<()> {
    require_vehicle("change_craft_stat")?;
    let Some(stat) = Stat::named(stat) else {
        let names = Stat::ALL.map(Stat::name).join(", ");
        return Err(rhai_err(format!(
            "no number of a vehicle is called {stat:?}. The names are {names}"
        )));
    };
    let request = CraftRequest::Tune {
        craft: craft_arg(craft)?,
        key: hook_number(key),
        stat,
        by: i32::try_from(thousandths).map_err(|_| rhai_err("the change is too large"))?,
        for_ms: u32_arg(for_ms, "for_ms")?,
    };
    self::request(request)
}

/// Asks for a change about a craft. Numbers that the engine does not allow are an error.
fn request(request: CraftRequest) -> Answer<()> {
    request.check().map_err(rhai_err)?;
    ask(Request::Craft(request))
}

/// The number of a record, a hardpoint or a seat. An empty text stands for none.
fn named(name: &str) -> InternId {
    match name {
        "" => InternId::NONE,
        name => InternId::of(name),
    }
}

/// A whole number or a decimal one.
pub(crate) fn number(value: &Dynamic, name: &str) -> Answer<f32> {
    let whole = value.as_int().map(|whole| whole as f32);
    (whole.or_else(|_| value.as_float())).map_err(|_| rhai_err(format!("{name} is no number")))
}

/// For whom a craft fights: `"party"`, or the number of a faction.
fn camp(faction: &Dynamic) -> Answer<Camp> {
    let is_party = |text: &str| text == "party";
    let is_party =
        (faction.read_lock::<rhai::ImmutableString>()).is_some_and(|text| is_party(&text));
    if is_party {
        return Ok(Camp::Party);
    }
    let number = faction.as_int().ok();
    (number.and_then(|number| u8::try_from(number).ok()))
        .map(Camp::Faction)
        .ok_or_else(|| {
            rhai_err("the faction is \"party\" or the number of a row of repute.2da, from 0 to 255")
        })
}

/// The craft flies to each of `places`, which are lists of three numbers.
fn send_craft(craft: i64, name: &str, places: &rhai::Array) -> Answer<()> {
    if !["go", "hold"].contains(&name) {
        return Err(rhai_err(format!(
            "send_craft needs the order \"go\" or \"hold\" and not {name:?}"
        )));
    }
    if places.is_empty() {
        return Err(rhai_err("send_craft needs at least one place"));
    }
    let mut ways = Vec::new();
    for place in places {
        let parts = place.read_lock::<rhai::Array>();
        let parts = parts.filter(|parts| parts.len() == 3);
        let parts = parts.ok_or_else(|| rhai_err("a place is a list of three numbers"))?;
        let at = [&parts[0], &parts[1], &parts[2]];
        let [x, y, z] = at.map(|part| number(part, "a part of a place"));
        ways.push([x?, y?, z?]);
    }
    for (nth, at) in ways.into_iter().enumerate() {
        let name = if nth == 0 { name } else { "then" };
        order_craft(craft, name, None, Some(at))?;
    }
    Ok(())
}

fn order_craft(craft: i64, name: &str, target: Option<SimId>, at: Option<[f32; 3]>) -> Answer<()> {
    require_vehicle("order_craft")?;
    let order = PilotOrder::number(name).ok_or_else(|| {
        let names = mod_abi::vehicle::order::NAMES.join(", ");
        rhai_err(format!("there is no order {name:?}. The names are {names}"))
    })?;
    request(CraftRequest::Order {
        craft: craft_arg(craft)?,
        order: PilotOrder::of(order, target, at).map_err(rhai_err)?,
    })
}

/// What a script describes that it wants.
pub(crate) struct Described(Map);

impl Described {
    /// `what` is the new thing with its article, and `names` are the values that it can have.
    pub(crate) fn new(new: Map, what: &str, names: &[&str]) -> Answer<Self> {
        if let Some(other) = new.keys().find(|key| !names.contains(&key.as_str())) {
            let names = names.join(", ");
            return Err(rhai_err(format!(
                "{what} has no value {other:?}. The names are {names}"
            )));
        }
        Ok(Self(new))
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// An empty list stands for a value that is not there.
    pub(crate) fn list(&self, name: &str) -> Answer<Array> {
        let Some(value) = self.0.get(name) else {
            return Ok(Array::new());
        };
        let list = value.clone().into_array();
        list.map_err(|_| rhai_err(format!("{name} is no list")))
    }

    /// An empty text stands for a value that is not there.
    pub(crate) fn text(&self, name: &str) -> Answer<String> {
        let Some(value) = self.0.get(name) else {
            return Ok(String::new());
        };
        let text = value.read_lock::<rhai::ImmutableString>();
        let text = text.ok_or_else(|| rhai_err(format!("{name} is no text")))?;
        Ok(text.to_string())
    }

    pub(crate) fn decimal(&self, name: &str) -> Answer<f32> {
        (self.0.get(name)).map_or(Ok(0.0), |value| number(value, name))
    }

    /// A number that can have a minus. 0 stands for a value that is not there.
    pub(crate) fn number(&self, name: &str) -> Answer<i64> {
        let value = self.0.get(name).map_or(Ok(0), |value| value.as_int());
        value.map_err(|_| rhai_err(format!("{name} is no whole number")))
    }

    pub(crate) fn whole(&self, name: &str) -> Answer<u32> {
        let value = self.0.get(name).map_or(Ok(0), |value| value.as_int());
        let value = value.map_err(|_| rhai_err(format!("{name} is no whole number")))?;
        u32_arg(value, name)
    }
}

/// Creates the object in space that `new` describes. `object` and `near` are needed.
fn create_object(new: Map) -> Answer<()> {
    require_space("create_object")?;
    const NAMES: [&str; 13] = [
        "object",
        "near",
        "key",
        "x",
        "y",
        "z",
        "vel_x",
        "vel_y",
        "vel_z",
        "turn_deg",
        "pitch_deg",
        "roll_deg",
        "stays_ms",
    ];
    let new = Described::new(new, "a new object", &NAMES)?;
    let object = new.text("object")?;
    if object.is_empty() || !new.0.contains_key("near") {
        return Err(rhai_err(
            "a new object needs `object`, the name of its record, and `near`, the number of a \
             vehicle or a character",
        ));
    }
    let three = |[x, y, z]: [&str; 3]| -> Answer<[f32; 3]> {
        Ok([new.decimal(x)?, new.decimal(y)?, new.decimal(z)?])
    };
    let new = mod_abi::space::NewObject {
        object: InternId::of(&object).0,
        near: new.whole("near")?,
        key: new.whole("key")?,
        at: three(["x", "y", "z"])?,
        vel: three(["vel_x", "vel_y", "vel_z"])?,
        turn_deg: three(["turn_deg", "pitch_deg", "roll_deg"])?,
        stays_ms: new.whole("stays_ms")?,
    };
    let new = NewObject::of(&new);
    let new = new.ok_or_else(|| rhai_err("the place, the speed or an angle is too large"))?;
    request(CraftRequest::CreateObject(new))
}

/// Creates the vehicle that `new` describes. `vehicle` and `near` are needed.
fn create_craft(new: Map) -> Answer<()> {
    require_vehicle("create_craft")?;
    const NAMES: [&str; 9] = [
        "vehicle", "near", "key", "pilot", "faction", "turn_deg", "x", "y", "z",
    ];
    let described = Described::new(new, "a new vehicle", &NAMES)?;
    let new = &described.0;
    let text = |name: &str| described.text(name);
    let decimal = |name: &str| described.decimal(name);
    let vehicle = text("vehicle")?;
    let near = new.get("near").and_then(|near| near.as_int().ok());
    let (false, Some(near)) = (vehicle.is_empty(), near) else {
        return Err(rhai_err(
            "a new vehicle needs `vehicle`, the name of its record, and `near`, the number of a \
             vehicle or a character",
        ));
    };
    let pilot = named(&text("pilot")?);
    let camp = new.get("faction").map(camp).transpose()?;
    let pilot = match (pilot, camp) {
        (InternId::NONE, _) => None,
        (pilot, Some(camp)) => Some((pilot, camp)),
        (_, None) => return Err(rhai_err("a vehicle with a pilot needs a `faction`")),
    };
    let at = [decimal("x")?, decimal("y")?, decimal("z")?];
    let whole = NewCraft::whole(decimal("turn_deg")?, at);
    let (turn, at_cm) = whole.ok_or_else(|| rhai_err("the place or the angle is too large"))?;
    request(CraftRequest::Create(NewCraft {
        vehicle: InternId::of(&vehicle),
        pilot,
        near: SimId(u32_arg(near, "near")?),
        key: described.whole("key")?,
        turn,
        at_cm,
        exact: None,
    }))
}

/// Sends a ship on a journey to `place`, which is empty when the journey needs none.
fn start_travel(craft: i64, how: &str, place: &str) -> Answer<()> {
    require_space("start_travel")?;
    let number = Journey::number(how).ok_or_else(|| {
        let names = mod_abi::space::journey::NAMES.join(", ");
        rhai_err(format!(
            "there is no journey {how:?}. The names are {names}"
        ))
    })?;
    request(CraftRequest::Travel {
        craft: craft_arg(craft)?,
        journey: Journey::of(number, named(place)).map_err(rhai_err)?,
    })
}
