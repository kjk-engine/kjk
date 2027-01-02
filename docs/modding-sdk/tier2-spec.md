# Tier-2 mods

A Tier-2 mod is a Tier-1 mod (`tier1-spec.md`) that also brings a script, which reacts to the
story. The game calls a function of the script when something happens, for example when the player enters a module, when
a creature dies or when a quest reaches a new stage. The script can keep values and tables in the
save, send events to other mods, ask a mod with a service a question, and ask the game for trades,
creatures and skips of time.

The scripts are written in the language Rhai (<https://rhai.rs/book/>). They are ordinary text
files, so a modder needs no compiler.

A script cannot run every tick. Code that has to run in every tick belongs into a WebAssembly
module (`tier3-spec.md`). Such a module can also hear the events of this document and answer the
questions of other mods.

Three samples belong to this document.
- `samples/mods/bounty-board` is a script. It pays a reward when certain creatures die.
- `samples/mods/bounty-prices` is a WebAssembly module with a service. The Bounty Board asks it
  how much a bounty is worth.
- `samples/mods/faction-ledger` is a script with a small module for its prices. It adds three guilds with ranks, and a screen that
  shows them.

## The manifest

```toml
[mod]
id = "my-mod"
name = "My Mod"
version = "0.1.0"
game = "tsl"
tier = 2
engine_api = "0.2"

[requires]
interfaces = ["kjk.store@1", "kjk.interop@1"]

[capabilities]
scripts = true
kv = true

[kv]
max_bytes = 8192
max_keys = 64
all_peers_max_bytes = 512
exported_prefixes = ["public."]

[scripts]
entry = "scripts/my_mod.rhai"
priority = 0
entities = ["g_assassindrd01"]
conditions = ["has_bounty"]

[events.subscribe]
"bounty.*" = true
"character.died" = { with_player = true }

[streaming]
multi_cell = true
```

`multi_cell = true` says that the script works when several areas are active at once. A server
refuses a script without it. `docs/MODS.md`, "Mods in a game with several active areas", says what
to check before.

`[scripts]` has these keys. Only `entry` is needed.

| Key | Meaning |
|---|---|
| `entry` | The script file. It ends in `.rhai`, lies inside the mod's folder and has at most 256 KiB. |
| `priority` | A whole number. Of two scripts that hear the same event, the one with the lower number runs first. With equal numbers the mod that was loaded first runs first. |
| `modules` | `on_module_enter` is called only for these modules. Without this key it is called for all of them. |
| `triggers` | `on_trigger` is called only for triggers with these tags. |
| `items` | `on_item_use` is called only for these items. |
| `entities` | `on_entity_death` is called only for creatures with these tags. |
| `quests` | `on_quest_stage` is called only for these quests. |
| `conditions` | The scripts of conversations that `on_dialog_cond` answers. See "Conditions of conversations". |
| `topics` | An older way to name the topics that `on_event` hears. New mods use `[events.subscribe]`. |

`[kv]` sets the limits of the values that the mod keeps.

| Key | Most | Meaning |
|---|---|---|
| `max_bytes` | 32,768 | The bytes of all keys and values together. |
| `max_keys` | 256 | How many values the mod keeps. |
| `all_peers_max_bytes` | 1,024 | The bytes of the values that every player's game knows. |
| `exported_prefixes` | | Other mods can read the values whose keys begin with one of these texts. |

The sections `[tables.<name>]`, `[encounters.<name>]` and `[session]` are described in
`campaign.md`.

The game adds up `max_bytes` of all mods in a profile, and the sum can be 256 KiB. It also adds
up `all_peers_max_bytes`, and that sum can be 4,096 bytes. A profile above one of these limits is
refused. A mod that leaves these keys out asks for the most that one mod can have, so that only
four such mods fit into one profile. Always write down the small numbers that the mod needs.

A key has at most 128 bytes, and a text at most 256 bytes.

## The functions that the game calls

A script can name constants at its top, for example `const REWARD = 500;`. All functions can use
them. The value can be a number, a text, a list or a map. Everything else that stays between two calls has to be kept in the save.
Do not keep it in a variable at the top of the script. The save does not have such a variable, and
`kjk mod test` fails for a mod that changes one.

A script contains any of these functions. Each one gets one argument, `ctx`, with these fields.

| Function | Called when | Fields of `ctx` |
|---|---|---|
| `on_module_enter(ctx)` | The players enter a module. | `module_tag` |
| `on_entity_death(ctx)` | A creature or a player dies. | `victim_tag`, `victim`, `killer` |
| `on_trigger(ctx)` | A living character walks into a trigger. | `trigger`, `actor` |
| `on_quest_stage(ctx)` | A quest of the journal gets a new state. | `quest`, `stage` |
| `on_item_use(ctx)` | Somebody uses an item. | `item`, `user`, `target` |
| `on_dialog_action(ctx)` | A line of a conversation runs a script. | `tag` (the script's name in lower case letters), `speaker` |
| `on_dialog_cond(ctx)` | A conversation asks a condition of `[scripts].conditions`. | `tag`, `speaker`, `listener` |
| `on_event(ctx)` | Something happens that the mod listens to. | `topic`, `payload`, `payload_utf8`, `payload_bytes`, `binary`, `data`, `actors`, `emitter_mod_index`, `wave`, `sequence`, `tick`, `cell` |
| `on_save_upgrade(from, to)` | A save of an older version of the mod is loaded. | |

The numbers `victim`, `killer`, `actor`, `user`, `target` and `speaker` name a character or a
thing. They stay the same in one game. The number 4294967295 means that there is none, for
example when a creature dies without a killer.

In `on_event`, `payload` is the text of the event. `binary` has the same payload as a `binary`
value, for a mod that sends numbers instead of a text (section "Binary values"). `payload_bytes` is
an array with the same bytes as whole numbers from 0 to 255. New mods use `binary`, because it
needs less work. `payload_utf8` is `false` when the bytes are no text. Then `payload` has only the
part that can be read, and at most 960 bytes of it. `data` has the facts of an event of the game
itself, for example `ctx.data.tag`, and is missing for the events of other mods. `actors` has two
entries, and an entry is `()` when there is no character or thing. `emitter_mod_index` is
4294967295 for the game itself. `wave` tells in which round of the tick the event is handled, and
`sequence` numbers the events of one tick. `tick` is the number of the tick, and `cell` is the
number of the area in which the event happened. Both are whole numbers.

`kjk mod check` warns about a script without any of these functions. It refuses a script with a
function that the game would have to call every tick, such as `on_tick`.

If a call fails, the game undoes everything that this call did. The log names the mod and the
error. The next event calls the function again.

## The functions that a script can call

### Values in the save

| Function | Result |
|---|---|
| `kv_get(key)` | The value of `key`, or `()` when the mod keeps no such value. |
| `kv_set(key, value)` | Keeps `value`. It can be `true` or `false`, a whole number, a number with a fraction, a text, or a `binary` value. |
| `kv_remove(key)` | Forgets the value, and tells whether it was there. |
| `kv_get_synced(key)`, `kv_set_synced(key, value)`, `kv_remove_synced(key)` | The same for values that every player's game knows. A mod's own screens can show them. |
| `kv_read_exported(mod, key)`, `kv_read_exported_synced(mod, key)` | A value of another mod, which has to export it. |

The two kinds of values are separate. `kv_get("a")` does not find what
`kv_set_synced("a", 1)` kept.

### Events, players and other mods

| Function | Result |
|---|---|
| `emit_event(topic, payload)` | Sends an event to every mod that listens to `topic`. The payload is a text or a `binary` value, with at most 512 bytes. |
| `emit_event(topic, payload, first, second)` | The same, and names two characters or things that the event is about. `()` stands for nobody. |
| `permanent_id(who)` | The permanent number of a character, a ship or a thing. Nothing else ever gets the same one, so it is right for logs and tables. `campaign.md` describes it. |
| `entity_of(number)` | Whose permanent number it is, or `()`. |
| `emit_notice(tag, payload)` | Tells every player's game something. The view code of the same mod receives the payload, which is a text or a `binary` value. |
| `service_has(interface)` | Whether a mod of the profile answers questions to `interface`. |
| `service_call(interface, method, request)` | Asks that mod. When the request is a text, the answer is a text. When the request is a `binary` value, the answer is one too. If the mod cannot answer, the whole call of the script fails. |

### Binary values

A WebAssembly module often keeps several numbers side by side in one value, such as a price and
a date in one row of a table. A text cannot hold every byte, so a script reads and writes such
values with the type `binary`. It has at most 4,096 bytes. The lowest byte of each number comes
first, as in the memory of a module. `at` is the place of a byte, and the first byte has the
place 0.

| Function | Result |
|---|---|
| `binary()` | An empty value. |
| `binary(length)` | A value with `length` bytes that are all 0. |
| `binary([1, 2, 255])`, `binary("text")` | A value with these bytes. |
| `value.len` | How many bytes it has. |
| `value[at]`, `value[at] = 7` | One byte, from 0 to 255. |
| `value.push(byte)` | Adds one byte at the end. |
| `value.push_u16(number)`, `push_u32`, `push_i32`, `push_i64`, `push_f32` | Adds a number with 2, 4, 4, 8 or 4 bytes at the end. |
| `value.read_u16(at)`, `read_u32`, `read_i32`, `read_i64`, `read_f32` | The number that begins at the place `at`. |
| `value.append(more)` | Adds a text or another `binary` value at the end. |
| `value.slice(at, length)` | A part of it as a new value. |
| `value.to_text()`, `value.to_array()` | The bytes as a text, or as a list of numbers. The call of the script fails when the bytes are no text. |

A script pays one operation for each 16 bytes that it creates or copies. This script changes the
second number of a row that a module also uses:

```rhai
let row = table_get_binary("prices", "taris");
let sold = row.read_u32(4);
let changed = row.slice(0, 4);
changed.push_u32(sold + 1);
table_set("prices", "taris", changed);
```

### Tables

A table has many rows and is a part of the save. The mod declares it in `mod.toml`
(`campaign.md`, "Tables"). In a script a value is a text or a `binary` value, and a key is a whole number or
a text, as the table declares it.

| Function | Result |
|---|---|
| `table_get(table, key)` | The value of the row, or `()` when there is no such row. |
| `table_get_binary(table, key)` | The same value as a `binary` value. |
| `table_set(table, key, value)` | Sets the row to a text or to a `binary` value. The call of the script fails when the table is full or the value is too long. |
| `table_remove(table, key)` | Removes the row, and tells whether it was there. |
| `table_len(table)` | How many rows the table has. |
| `table_scan(table, start, most)` | At most `most` rows from the key `start` on, in the order of the keys. Each row is a map with `key` and `value`. A scan reads at most 512 rows. |
| `table_scan_binary(table, start, most)` | The same rows, and each `value` is a `binary` value. |

### Characters, stores and money

`campaign.md` describes the owners, the parts of a trade and the answers.

| Function | Result |
|---|---|
| `read_purse(owner, currency)` | The money of an owner, for example `read_purse("party", "credits")`. |
| `query_inventory(owner)` | What an owner has. Each entry is a map with `item`, `count` and `endless`. |
| `read_store_stock(store)` | The same for a store. `endless` is `true` when the store never runs out of the item. |
| `read_item_base_cost(item)` | What an item is worth by the game's data, or `()` when the area does not know it. |
| `request_trade(number, actor, parts)` | Asks for a trade. |
| `adjust_store_stock(store, item, change)` | Asks that a store gets more of an item, or has less of it. |

A part of a trade is a map with `from` and `to`, and with one of these.
- `credits` is an amount of the game's money.
- `money` and `currency` are an amount of another money.
- `item` and `count` are items. Without `count` it is one item.

### The campaign

| Function | Result |
|---|---|
| `read_campaign_clock()` | The campaign's clock in milliseconds. |
| `read_current_location(who)` | A map with `module_tag`, `cell`, `x`, `y` and `z`, or `()`. The place is in metres. |
| `find_object(tag)`, `find_object(tag, nth)` | The number of the first or of another object with this tag, or `()`. The first one is number 0. |
| `read_journal_stage(quest)` | The stage of a quest, or `()`. |
| `read_global_var(name)` | One of the game's global variables, or `()`. |
| `set_journal_stage(quest, stage)` | Asks that a quest reaches a stage. |
| `spawn_encounter(name, near)` | Asks for the creatures of `[encounters.<name>]` near a character. |
| `despawn_mod_entity(creature)` | Asks that a creature of the mod disappears. |
| `advance_campaign_clock(seconds)` | Asks for a skip of time. |

### Vehicles

The scripts of KOTOR mods in NWScript have functions of the same kind
([`vehicle-scripts.md`](vehicle-scripts.md)).

A vehicle has a number, as a character has. The first entry of `ctx.actors` in an event about a
vehicle is that number. The names of vehicles, parts, seats and hardpoints are texts.

| Function | Result |
|---|---|
| `list_crafts()`, `list_crafts(after)` | The numbers of the vehicles, from the lowest one above `after` on. Without `after` or with 0 the list begins with the first vehicle. |
| `read_craft(craft)` | A map with what is known of the vehicle, or `()`. |
| `read_craft_cargo(craft)` | The mass of the cargo in kilograms, or `()` when there is no such vehicle. |
| `read_craft_parts(craft)` | One map for each part, with `part`, `hardpoint`, `integrity`, `heat`, `wait_ms`, `works`, `is_active`, `is_on` and `is_too_hot`. |
| `read_craft_seats(craft)` | One map for each seat, with `seat`, `occupant`, `steers`, `is_player`, `has_crew`, `crew_skill` and `is_locked`. |
| `read_craft_contacts(craft)` | One map for each vehicle that the sensors have found, with `craft`, `vehicle`, `level`, `age_ms`, `is_enemy`, the place `x`, `y`, `z` and the speed `vel_x`, `vel_y`, `vel_z`. `level` is `detected`, `identified` or `scanned`. `hull` is the share of the hull that is left, and `strength` says how strong the vehicle is compared with others. Both are 0 until the vehicle is identified. |
| `read_ship(craft)` | A map that says where in the galaxy the ship is, or `()` when the game has no star systems. |

The map of `read_craft` has these entries.
- `vehicle` is the name of the record.
- `cell`, `x`, `y`, `z` and `vel_x`, `vel_y`, `vel_z` are the place in metres and the speed in
  metres per second. Only places in the same cell can be compared.
- `hull`, `hull_most`, `shield`, `shield_most` and `sides` are the points of the hull and of the
  shields. `shield` is a list with the front, the rear, the left and the right.
- `sensors_m` is how far the sensors reach, and `signature` is how easy the vehicle is to find.
- `is_out`, `is_party`, `is_steered`, `is_grounded`, `is_docked`, `travels`, `in_space` and
  `is_object` are `true` or `false`. `is_object` is `true` for an object in space, such as a mine.
- `pilot` is the character who steers, `faction` is the faction, and `target` is the vehicle that
  the AI pilot attacks. Each of them is `()` when there is none.

The map of `read_ship` has these entries. The first four are names of records, or `()` when there
is none.
- `system` is the star system.
- `near` is the planet, the station or the point of interest whose space the ship is in.
- `site` is the landing place where the ship stands.
- `goal` is where the journey goes.
- `near_km` is the distance to the middle of `near` in kilometres.
- `journey` is `none`, `charges`, `cruises`, `jumps`, `lands` or `rises`.
- `left_ms` is how long the charge, the jump, the landing or the launch still takes.

The next functions ask for a change. When the change is not possible, the mod receives the event
`change.refused` (`campaign.md`).

| Function | What it asks for |
|---|---|
| `change_craft_stat(craft, key, stat, thousandths, for_ms)` | A number of the vehicle is higher or lower for some time. |
| `change_craft_hull(craft, points)` | The hull gets points back, or loses them when `points` is below 0. |
| `set_craft_part(craft, hardpoint, integrity)` | A part is damaged or repaired. A whole part has 1000. |
| `switch_craft_part(craft, hardpoint, is_on)` | A part is switched on or off. |
| `refit_craft_part(craft, hardpoint, part)` | A new part comes into the hardpoint. With `""` the hardpoint is empty. |
| `set_craft_pilot(craft, pilot, faction)` | The vehicle gets another AI pilot. With `""` it has none. `faction` is `"party"` or a number. |
| `order_craft(craft, order)`, `order_craft(craft, order, target)`, `order_craft(craft, order, x, y, z)` | The AI pilot does something else. |
| `send_craft(craft, order, places)` | The AI pilot flies to several places, one after the other. `order` is `"go"` or `"hold"`. |
| `create_craft(map)` | A new vehicle appears. |
| `create_object(map)` | A new object appears in space. |
| `remove_craft(craft)` | A vehicle or an object that this mod created disappears. With `remove_vehicles = true` under `[capabilities]` in `mod.toml` it can be any vehicle or object. The change is refused while somebody is in the vehicle, and when the vehicle has rooms of its own. |
| `seat_character(who, craft, seat)` | A character takes a seat. With `""` it takes the first free one. A locked seat stays empty. The check of a seat is not asked. The change is refused when the character sits in another vehicle, or when the vehicle has rooms of its own. |
| `unseat_character(who)` | A character gets up from its seat. In a vehicle with rooms it stands beside its seat in the next tick. It stays in the seat when there is no room for it. |
| `set_crew_skill(craft, seat, skill)` | The crew member without a body in the seat has this skill, from 0 to 255. -1 stands for what the record of the seat says. |
| `set_craft_gunner(craft, seat, gunner)` | The gunner with this record fires the guns of the seat while no player does, for example `kjk.vehicles:gunner/veteran`. `""` stands for what the record of the seat says. A seat without a crew member gets one. |
| `lock_craft_seat(craft, seat, is_locked)` | A seat is locked or unlocked. Nobody can enter a locked seat. Whoever sits there stays. |
| `set_craft_cargo(craft, kg)` | The cargo of the craft has this mass from now on, in kilograms, from 0 to 16,000,000. A heavier craft speeds up and brakes more slowly. |
| `dock_craft(craft)`, `undock_craft(craft)` | A ship docks at the port within its reach, or leaves its port. |
| `start_travel(craft, how)`, `start_travel(craft, how, place)` | A ship goes on a journey. |

`stat` is one of `mass`, `accel`, `brake`, `left_accel`, `right_accel`, `up_accel`, `down_accel`,
`pitch`, `yaw`, `roll`, `top_speed`, `boost_speed`, `shield`, `shield_recharge`, `sensors`,
`signature`, `jump_time`, `thrust`, `turn` and `spread`. `thrust` stands for all six ways to speed
up, and `turn` for all three ways to turn. `spread` is how far the shots of the guns stray. `thousandths` goes from -1000, which makes the number 0, to
9000, which makes it ten times as large. The change ends by itself after `for_ms` milliseconds,
which is at most an hour. `key` is a text that the script chooses. A new change with the same
`key` takes the place of the one before.

`order` is one of these words.

| Word | What the AI pilot does |
|---|---|
| `free` | It attacks the enemies that it finds. |
| `follow` | It joins the squad of the vehicle `target` and attacks nobody. Without a target it stays in its squad. |
| `attack` | It attacks the vehicle `target` and nobody else. |
| `hold` | It goes to the place, stays there and attacks nobody. Without a place it stays where it is. |
| `go` | It goes to the place, and attacks the enemies that it finds on its way. |
| `then` | It goes to the place after the places that it was sent to before. After `hold` it attacks nobody on its way, and after `go` it attacks the enemies that it finds. |

A crew member without a body works in a seat while nobody sits there. The skill of a crew member
who fires guns counts like points of Dexterity modifier and Awareness of a companion. The skill of
one who repairs counts like ranks in Repair. A seat without such a crew member gets one from
`set_crew_skill`, when it has guns that the pilot does not fire or the channel `repair`. In
`read_craft_seats`, `has_crew` tells whether a seat has such a crew member, and `crew_skill` is
the skill. `is_locked` tells whether nobody can enter the seat.

The mod hears `vehicle.arrived` when the vehicle is within 100 m of the place.

`send_craft` sends a vehicle to a list of places. Each place is a list of three numbers in metres, in
the cell of the vehicle. The mod hears `vehicle.arrived` at each place, and the vehicle flies on to
the next one. It stays at the last one. Any other order ends the route. At most 32 places can wait
after the one that the vehicle flies to now. Each place counts as one change.

```rhai
let ship = read_craft(own);
send_craft(own, "go", [
    [ship.x + 1000, ship.y, ship.z],
    [ship.x + 1000, ship.y + 1000, ship.z],
    [ship.x, ship.y, ship.z],
]);
```

`create_craft` takes a map. A mod can create 8 vehicles in a tick.

```rhai
create_craft(#{
    vehicle: "kjk.vehicles:vehicle/courier",
    near: ctx.actors[0],
    pilot: "kjk.vehicles:pilot/patrol",
    faction: "party",
    x: 300, y: 0, z: 50,
    key: 5,
});
```

| Entry | Meaning |
|---|---|
| `vehicle` | The record of the vehicle or of a loadout. |
| `near` | The vehicle or the character near which it appears. |
| `x`, `y`, `z` | How far from there it appears, in metres to the front, to the left and up. Without them each is 0. |
| `turn_deg` | How far it is turned to the left from the direction of `near`. |
| `pilot`, `faction` | The record of its AI pilot, and the side on which the pilot is. |
| `key` | A whole number that the mod chooses. The events `vehicle.created` and `change.refused` repeat it. |

When `near` is a character on foot, the vehicle stands on the ground at that place. This is so on a
planet and on a landing pad in space. When something is in the way, the mod hears `change.refused` with
the reason `room`, and it can try another place. The sample project Wayfarers tries five places around
the character. When `near` is a vehicle in open space, the new vehicle appears higher up if another
vehicle is in the way.

An item can call a vehicle. The list `items` in the section `[scripts]` of `mod.toml` names the item, as
in `items = ["my_remote"]`, and the script has this function.

```rhai
fn on_item_use(ctx) {
    create_craft(#{ vehicle: "my_mod:vehicle/speeder", near: ctx.user, x: 5, z: 1 });
}
```

The name in the list is that of the `.uti` file of the item. The item needs a property that casts a spell,
and the spell needs a script (`ImpactScript` in `spells.2da`). The game tells a mod only about such items.
The sample project Settlers calls its speeder in this way and lets nobody call a second one.

`create_object` takes a map too. It works only in open space. A mod can create 16 objects in a tick,
and a cell can have 512 of them.

```rhai
create_object(#{
    object: "kjk.vehicles:object/cargo_capsule",
    near: ctx.actors[0],
    x: 0, y: 0, z: 20,
    vel_x: 5,
    stays_ms: 600000,
    key: 6,
});
```

| Entry | Meaning |
|---|---|
| `object` | The record of the object (`docs/VEHICLES.md`, section "Objects in space"). |
| `near` | The vehicle near which it appears. |
| `x`, `y`, `z` | How far from there it appears, in metres to the front, to the left and up. |
| `vel_x`, `vel_y`, `vel_z` | How fast it drifts, in metres per second along the axes of the cell. These are the same axes as in the map of `read_craft`. Without them it does not move. |
| `turn_deg`, `pitch_deg`, `roll_deg` | How it is turned, from the direction of `near`. |
| `stays_ms` | How long it stays, in milliseconds. Without this entry the record decides. |
| `key` | A whole number that the mod chooses. The event `space.object.created` repeats it. |

`change_craft_hull` also damages an object, and `read_craft` reads one.

`how` is `cruise`, `jump`, `land`, `launch` or `stop`. `place` is the record of a planet, a
station, a star system or a landing area (`docs/STAR-SYSTEMS.md`).

The functions for tables, money, the campaign and vehicles work in `on_event` and the other
functions that events call. A condition of a conversation cannot use them. It can read the
factions ("Conditions of conversations").

### Numbers

| Function | Result |
|---|---|
| `rng_u32()` | A random whole number from 0 to 4,294,967,295. Every replay of the same game gets the same one. |
| `parse_int(text)` | The whole number that the text names, for example in the answer of a service. The call fails when the text is something else. |
| `abs_i`, `min_i`, `max_i`, `clamp_i` | For whole numbers. |
| `abs_f`, `min_f`, `max_f`, `clamp_f`, `sqrt_f`, `floor_i`, `round_i` | For numbers with a fraction. |
| `canon_f32(number)` | The same number with a fraction, but -0.0 becomes 0.0, and every value that is no number becomes the same one. `kv_set` and `push_f32` do this by themselves. |
| `sin_deg`, `cos_deg`, `sin_rad`, `cos_rad`, `atan2_deg` | Angles. They give the same result on every computer. |

## Events

An event has a topic, a text and up to two characters or things. A mod names the topics that it
wants under `[events.subscribe]`. A topic with a dot needs quotation marks. A topic that ends in
`*` stands for all topics that begin with the text before it.

`true` means that the mod wants every event of the topic. A table can name filters. The game
applies them before it calls the mod, so they cost almost nothing.

| Filter | Only events |
|---|---|
| `with_player = true` | with a character that a player plays or controls. |
| `with_component = "NAME"` | with a character or thing that has this component of the mod (`[components.NAME]`). |

The game itself sends these events. Their text has one fact on each line, for example
`tag=g_assassindrd01`.

| Topic | Characters or things | Facts |
|---|---|---|
| `module.entered` | The character of the first player there. | `module` |
| `character.died` | The dead one and the killer. | `tag` |
| `trigger.entered` | The character and the trigger. | `tag` |
| `object.used` | The player's character, and the placeable or character that the player used. | `tag` |
| `quest.stage` | | `quest`, `stage` |
| `item.used` | The user and the target. | `item` |
| `dialog.action` | The speaker and the listener. | `tag` |
| `barter.completed` | The player's character and the store. | `item`, `price`, `kind` (`bought` or `sold`) |
| `item.acquired` | | `item`, `count` |
| `item.removed` | | `item`, `count` |
| `clock.skipped` | | `seconds` |
| `trade.accepted`, `trade.refused`, `change.refused` | | See `campaign.md`. |
| `faction.*`, `relation.*` | | See `factions.md`. |
| `actor.*` | | See `interactions.md`. |
| `screen.*` | The player's character, and what the screen is about. | See `screens.md`. |
| `vehicle.entered`, `vehicle.left` | The vehicle and the character. | `vehicle`, `seat` |
| `vehicle.pilot_left` | The vehicle and the pilot. | `vehicle`, `reason` (`left`, `dead` or `disconnected`) |
| `vehicle.damaged` | The vehicle, and the vehicle that fired. | `vehicle`, `shield`, `hull`, `overkill`, `weapon`, `type`, `gunner`, `part`, `part_index`, `x`, `y`, `z` |
| `vehicle.part_changed` | The vehicle, and the one whose hit did it. | `vehicle`, `part`, `record`, `instance`, `was`, `now` (`working`, `worn` or `broken`) |
| `vehicle.disabled` | The vehicle, and the one that did it. | The same as `vehicle.damaged`. Without a hit it has only `vehicle`. |
| `vehicle.destroyed` | The vehicle, and the one that did it. | `vehicle`, `reason` (`wreck` or `empty`) |
| `vehicle.arrived` | The vehicle. | `vehicle` |
| `vehicle.created` | The new vehicle, and the one near which it appeared. | `mod`, `key`, `vehicle` |
| `space.cell.entered` | The ship. | `vehicle`, `from` |
| `space.cell.left` | The ship. | `vehicle`, `to` |
| `space.travel.started`, `space.travel.ended` | The ship. | `vehicle`, `kind` (`cruise`, `landing` or `launch`), `to`, `from` |
| `space.jump.charging`, `space.jump.stopped`, `space.jump.entered`, `space.jump.exited` | The ship. | `vehicle`, `to` |
| `space.jump.interdicted` | The ship. | `vehicle`, and `lane` when the ship was on a hyperspace lane |
| `space.dock.requested` | The ship. | `vehicle` |
| `space.dock.granted` | The ship, and the one with the port. | `vehicle`, `to`, `port`, `by` (`port` or `beam`) |
| `space.dock.refused` | The ship. | `vehicle`, `reason` (`out_of_reach`, `badly_placed`, `no_clearance` or `held`) |
| `space.undocked` | The ship, and the one with the port. | `vehicle`, `to`, `port`, `by` (`port` or `beam`) |
| `space.tow.began` | The ship with the tow line, and what it tows. | `vehicle`, `to` |
| `space.tow.ended` | The ship with the tow line, and what it towed. | `vehicle`, `to`, `reason` (`let_go`, `torn`, `broken`, `gone`, `manned` or `moved`) |
| `space.contact.detected`, `space.contact.scanned` | The ship, and what it found. | `vehicle`, `level` (`detected`, `identified` or `scanned`), `contact`, `cargo` |
| `space.contact.lost` | The ship, and what it no longer finds. | `vehicle` |
| `space.object.created` | The new object, and the vehicle near which it appeared. | `mod`, `key`, `object` |
| `space.object.interacted` | The ship and the object. | `object`, `vehicle`, `by` (`key` or `near`), `who`, and `rescued` with the number of people whom the ship took on board |
| `space.object.destroyed` | The object, and the ship that did it. | `object`, `reason` (`damage`, `used` or `time`) |
| `space.abstract.tick` | | `seconds` |

The points of `vehicle.damaged` are those that the hit took from the shield and from the hull. The
place `x`, `y` and `z` is in centimetres from the middle of the vehicle. All hits of one vehicle
on another in the same tick are one event. The names of vehicles, parts and places are the names of
their records.

`object` is the name of the record of the object, and `who` is the number of the character who steers
the ship. An object also sends `vehicle.damaged` and `vehicle.disabled`, but never
`vehicle.destroyed`. An object that a mod removes with `remove_craft` sends no event.

A ship tells of its contacts when a player is on board, when it has rooms inside, or when it has a
component of a mod. `contact` is there from the moment in which the ship knows what it has found.
`cargo` is `none`, `own`, `dropped` or `loot` and is there only after a scan.

`space.abstract.tick` comes once a second in a campaign with traffic between the stars. `seconds` is
the time of the galaxy. A mod that works on the whole galaxy can use it as its clock.

`ctx.data` has these facts by their names. The word `module` belongs to the script language, so
the fact of `module.entered` is `ctx.data["module"]`.

`on_entity_death` and the other functions of the table above hear these events without an entry
in `[events.subscribe]`. A script with `on_event` but without any topic hears all events of other
mods and none of the game itself.

These limits hold in each tick.
- One mod gets at most 256 events.
- All mods together get at most 1,024 events.
- The event functions of all mods together have 400,000 units of fuel. The events that are left
  when the fuel is used up wait for the next tick. When only some of the mods heard an event, the
  others hear it first in the next tick. At most 1,024 events can wait. A call of a
  script counts 25,000 units toward this limit, and each of its operations 300 more. A call of a
  WebAssembly module counts 9,000 units and the fuel that it uses. A call that has begun goes on to
  its end, also when the fuel is used up.
- An event that a mod sends is handled in the same tick. When such events cause new events again
  and again, the fifth round waits for the next tick.

The game drops events above the first two limits, always the same ones on every computer. An
event that a filter refused does not count. The console command `mods costs` shows how many events
each mod got and how many it lost, and the log names a mod that lost events.

## Conditions of conversations

A line of a conversation can have a condition. It is the name of a script that answers whether
the line is shown. A mod can answer in the place of such a script.

1. Name the script under `[scripts].conditions`, for example `conditions = ["has_bounty"]`. A name
   has 1 to 16 letters, digits and underscores.
2. Write `has_bounty` as the condition of the line in the conversation (`Active` in a `.dlg`
   file). The script does not have to exist.
3. Answer in `on_dialog_cond(ctx)` with `true` or `false`. `ctx.tag` is the name in lower case
   letters. `ctx.speaker` is the character to whom the conversation belongs, and `ctx.listener` is
   the player's character who talks with it.

A mod with the interface `kjk.faction@1` can use the functions there that read the factions
([`factions.md`](factions.md)). This condition holds for a member of the City Watch with the rank 1
or higher and at least 100 points of fame.

```rhai
fn on_dialog_cond(ctx) {
    let rank = faction_rank(ctx.listener, "city:faction/watch");
    let known = faction_reputation(ctx.listener, "city:faction/watch");
    rank != () && rank >= 1 && known.fame >= 100
}
```

The function can only read. `kv_set` and `emit_event` fail there. A call that fails counts as
"no". Two mods that answer the same condition cannot be in one profile, and the message names
both.

## Services and capabilities

A mod that answers questions names an interface under `[[provides]]`. A mod that asks names it
under `[requires]` or `[optional_requires]`. Only a WebAssembly module can answer. A script can
only ask.

```toml
# In the mod that answers.
[[provides]]
interface = "kjk.bounty_prices@1"

# In the mod that asks. Without the other mod it still works.
[optional_requires]
interfaces = ["kjk.bounty_prices@1"]
```

The number after `@` is the version. It changes when the questions or answers change in a way
that breaks older mods.

- The game refuses a profile in which a needed interface is missing, and names the interface.
- When two mods provide the same interface, the game refuses the profile and names both. One mod
  can take the place of the other when the first one says `overridable = true` in `[[provides]]`
  and the second one names the interface in `overrides` under `[mod]`.
- A service can only read its own values. It cannot change anything.
- Services can ask each other, at most 4 calls deep. A service that would be asked a second time
  in the same chain is not called, and the caller gets an error.

The parts of kjk that a WebAssembly module or script can use have names of the same form, for
example `kjk.store@1` (`docs/WASM.md`, "Values, events and services"). No mod can provide them. A
script must name each engine interface it calls under `[requires].interfaces`:

- `kjk.store@1` for `table_*` functions (and `kv_*`, which `[capabilities].kv = true` also grants).
- `kjk.interop@1` for `emit_event`, `emit_notice`, `permanent_id`, `entity_of`, `service_has` and
  `service_call`.
- `kjk.economy@1` for purses, inventories, store stock, base costs and `request_trade`.
- `kjk.world@1` for campaign clock, location, object lookup, journal, globals and encounters.
- `kjk.vehicle@1` for reading, creating, ordering, refitting, seating and docking vehicles.
- `kjk.space@1` for `read_ship`, `start_travel` and `create_object`.
- `kjk.faction@1` for factions, reputation, agreements and groups (`factions.md`).
- `kjk.interact@1` for moves of two characters, unconscious characters, stealth and noise
  (`interactions.md`).
- `kjk.view_tables@1` for screens of the mod and their tables (`screens.md`).

Calling a function whose interface is not declared fails and rolls back the call.

## Limits of a call

One call of a function that answers an event can do 5,000 operations, together with the functions
that it calls. `on_dialog_cond` and `on_save_upgrade` can do 25,000. A call that needs more fails,
and the game undoes it. A mod should stay below half of the limit. The longest call of the sample
mods does 240 operations. A mod with more work, for example for every ship in each second, needs a
WebAssembly module (`tier3-spec.md`).

Some functions give maps, for example `table_scan`, `query_inventory`, `read_store_stock`,
`read_craft` and `read_craft_contacts`. Each field of such a map counts as one operation. A contact
has 13 fields, so a ship with 20 contacts costs 260 operations. Each number that `list_crafts` gives
counts as one operation too.

The lines outside of the functions run once, when the game loads the script. They can do 50,000
operations. All values that they leave for the functions can have 4,194,304 bytes together. Each
value counts as 16 bytes, and a text or a `binary` value also counts its own bytes. The game does
not load a script that needs more, and the message names the limit.

One operation counts as 10 units of fuel in `mods costs`. A text has at most 1,024 bytes, an array
at most 512 entries and a map at most 256.

A script knows no clock, no files and no network. Random numbers come from `rng_u32`. So two
players, or a replay, always get the same result.

## Trying a mod

```sh
# Makes a small mod with a script to begin with.
kjk mod new ./my-mod --template script --game tsl

# Checks the manifest and the script, and names the file and the line of an error.
kjk mod check ./my-mod

# Plays a short fight with the mod twice, and compares the two games.
kjk mod test ./my-mod --verify-determinism --verify-rollback

# Plays a module without a window, with the mod on top of the clean game.
cargo run --release -p launcher -- playthrough tsl 101per "wait 30s" --mod ./my-mod
```

`kjk mod test` puts a player and an enemy into a small area. The mod hears each event that it
subscribes to, without the facts of the event, and a day of the campaign passes at once.
`--verify-determinism` plays this in two new games. `--verify-rollback` goes back to the middle of
the game and plays the second half again. The test fails when the two states are not equal, or when
the mod cannot be loaded. A state has the characters, the values, tables and components of the mod,
and the money, items and quests of the campaign. The report has the number of calls of the mod's
functions, and how many of them failed. The test also fails when no call succeeded, or when a call
that was not for an event failed. A single call for an event may fail, because the events have no
facts here. The test plays the mod alone, so it cannot test a mod that
needs other mods.

The last command needs kjk's source, because a released kjk does not have `playthrough`
(`docs/BUILD.md`). It writes `mod_events.txt` into the folder of the run. It lists every event of the
run, also those that no mod listens to. `facts.json` says what the code of each mod cost and
whether a call failed.

In a running game the console command `mods costs` lists the same costs.

## Playing together

Only the host runs scripts. The other players get the values that `kv_set_synced` keeps, the
notices, and everything that the script changes in the game. All players still need the same mod,
because the profile is compared before the game starts.

## Builds of kjk

The release builds of kjk run scripts. A build without the cargo feature `script-mods` refuses a
profile with a script and names the mod.
