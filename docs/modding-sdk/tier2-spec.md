# Tier-2 mods: scripts that react to the story

A Tier-2 mod is a Tier-1 mod (`tier1-spec.md`) that also brings a script. The game calls a
function of the script when something happens, for example when the player enters a module, when
a creature dies or when a quest reaches a new stage. The script can keep values in the save,
send events to other mods, and ask a mod with a service a question.

The scripts are written in the language Rhai (<https://rhai.rs/book/>). They are ordinary text
files, so a modder needs no compiler.

A script cannot run every tick. Code that has to run in every tick belongs into a WebAssembly
module (`tier3-spec.md`). Such a module can also hear the events of this document and answer the
questions of other mods.

Two samples belong to this document.
- `samples/mods/bounty-board` is a script. It pays a reward when certain creatures die.
- `samples/mods/bounty-prices` is a WebAssembly module with a service. The Bounty Board asks it
  how much a bounty is worth.

## The manifest

```toml
[mod]
id = "my-mod"
name = "My Mod"
version = "0.1.0"
game = "tsl"
tier = 2
engine_api = "0.2"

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
```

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

The game adds up `max_bytes` of all mods in a profile, and the sum can be 256 KiB. It also adds
up `all_peers_max_bytes`, and that sum can be 4,096 bytes. A profile above one of these limits is
refused. A mod that leaves these keys out asks for the most that one mod can have, so that only
four such mods fit into one profile. Always write down the small numbers that the mod needs.

A key has at most 128 bytes, and a text at most 256 bytes.

## The functions that the game calls

A script contains any of these functions. Each one gets one argument, `ctx`, with these fields.

| Function | Called when | Fields of `ctx` |
|---|---|---|
| `on_module_enter(ctx)` | The players enter a module. | `module_tag` |
| `on_entity_death(ctx)` | A creature or a player dies. | `victim_tag`, `victim`, `killer` |
| `on_trigger(ctx)` | A living character walks into a trigger. | `trigger`, `actor` |
| `on_quest_stage(ctx)` | A quest of the journal gets a new state. | `quest`, `stage` |
| `on_item_use(ctx)` | Somebody uses an item. | `item`, `user`, `target` |
| `on_dialog_action(ctx)` | A line of a conversation runs a script. | `tag` (the script's name in lower case letters), `speaker` |
| `on_dialog_cond(ctx)` | A conversation asks a condition of `[scripts].conditions`. | `tag`, `speaker` |
| `on_event(ctx)` | Something happens that the mod listens to. | `topic`, `payload`, `data`, `actors`, `emitter_mod_index`, `wave`, `sequence`, `tick` |
| `on_save_upgrade(from, to)` | A save of an older version of the mod is loaded. | |

The numbers `victim`, `killer`, `actor`, `user`, `target` and `speaker` name a character or a
thing. They stay the same in one game. The number 4294967295 means that there is none, for
example when a creature dies without a killer.

In `on_event`, `payload` is the text of the event. `data` has the facts of an event of the game
itself, for example `ctx.data.tag`, and is missing for the events of other mods. `actors` has two
entries, and an entry is `()` when there is no character or thing. `emitter_mod_index` is
4294967295 for the game itself. `wave` tells in which round of the tick the event is handled, and
`sequence` numbers the events of one tick.

`kjk mod check` warns about a script without any of these functions. It refuses a script with a
function that the game would have to call every tick, such as `on_tick`.

If a call fails, the game undoes everything that this call did. The log names the mod and the
error. The next event calls the function again.

## The functions that a script can call

### Values in the save

| Function | Result |
|---|---|
| `kv_get(key)` | The value of `key`, or `()` when the mod keeps no such value. |
| `kv_set(key, value)` | Keeps `value`. It can be `true` or `false`, a whole number, a number with a fraction, or a text. |
| `kv_remove(key)` | Forgets the value, and tells whether it was there. |
| `kv_get_synced(key)`, `kv_set_synced(key, value)`, `kv_remove_synced(key)` | The same for values that every player's game knows. A mod's own screens can show them. |
| `kv_read_exported(mod, key)`, `kv_read_exported_synced(mod, key)` | A value of another mod, which has to export it. |

The two kinds of values are separate. `kv_get("a")` does not find what
`kv_set_synced("a", 1)` kept.

### Events, players and other mods

| Function | Result |
|---|---|
| `emit_event(topic, text)` | Sends an event to every mod that listens to `topic`. The text has at most 512 bytes. |
| `emit_notice(tag, text)` | Tells every player's game something. The view code of the same mod receives it. |
| `service_has(interface)` | Whether a mod of the profile answers questions to `interface`. |
| `service_call(interface, method, text)` | Asks that mod, and gives its answer as a text. If the mod cannot answer, the whole call of the script fails. |

### Numbers

| Function | Result |
|---|---|
| `rng_u32()` | A random whole number from 0 to 4,294,967,295. Every replay of the same game gets the same one. |
| `parse_int(text)` | The whole number that the text names, for example in the answer of a service. The call fails when the text is something else. |
| `abs_i`, `min_i`, `max_i`, `clamp_i` | For whole numbers. |
| `abs_f`, `min_f`, `max_f`, `clamp_f`, `sqrt_f`, `floor_i`, `round_i` | For numbers with a fraction. |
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
| `module.entered` | | `module` |
| `character.died` | The dead one and the killer. | `tag` |
| `trigger.entered` | The character and the trigger. | `tag` |
| `quest.stage` | | `quest`, `stage` |
| `item.used` | The user and the target. | `item` |
| `dialog.action` | The speaker and the listener. | `tag` |

`on_entity_death` and the other functions of the table above hear these events without an entry
in `[events.subscribe]`. A script with `on_event` but without any topic hears all events of other
mods and none of the game itself.

These limits hold in each tick.
- One mod gets at most 256 events.
- All mods together get at most 1,024 events.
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
   letters.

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

The parts of kjk that a WebAssembly module can use have names of the same form, for example
`kjk.store@1` (`docs/WASM.md`, "Values, events and services"). No mod can provide them.

## Limits of a call

One call of a function can do 25,000 operations, together with the functions that it calls. A
call that needs more fails, and the game undoes it. One operation counts as 10 units of fuel in
`mods costs`. A text has at most 1,024 bytes, an array at most 512 entries and a map at most 256.

A script knows no clock, no files and no network. Random numbers come from `rng_u32`. So two
players, or a replay, always get the same result.

## Trying a mod

```sh
# Checks the manifest and the script, and names the file and the line of an error.
kjk mod check ./my-mod

# Plays a module without a window, with the mod on top of the clean game.
cargo run --release -p launcher -- playthrough tsl 101per "wait 30s" --mod ./my-mod
```

The second command needs kjk's source, because a released kjk does not have `playthrough`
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
