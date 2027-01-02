# Screens of mods

This guide is for mods with a market, a list of factions, a bounty board, a garage for speeders
and ships, or anything else that needs a screen of its own. The functions belong to the interface
`kjk.view_tables@1`. Scripts (`tier2-spec.md`), WebAssembly modules (`tier3-spec.md`) and view
modules share them.

- A screen is a text file of the mod. It has the same form as the layout files of kjk.
- A key, a script, a module or a conversation opens the screen.
- A screen can have tables. The code of the mod fills them, and the game asks only for the rows
  that the player sees.
- The mod hears which button the player pressed and which row the player chose.
- In co-op each player has their own screen. A mod sends its rows to one player.

The code of the mod runs on the computer of the host. The screen runs on the computer of the
player. Nothing is sent while no screen is open.

The sample `samples/mods/dynamic-economy` has a market with 50 rows, and the sample
`samples/mods/faction-ledger` has a list of factions that is written as a script. The sample
`samples/mods/garage` sells parts for the vehicle in which the player sits.

## The file of a screen

The file is `ui/screens/<name>.toml`. The name has 1 to 48 small letters, digits, `_`, `-` and `.`.
The mod needs `ui = true` under `[capabilities]`, and `kjk.view_tables@1` in the list `interfaces`
under `[requires]`.

```toml
# ui/screens/market.toml
frame = [800, 600]

[screen]
title = "Galactic Commodity Exchange"
cursor = "free"
pause_policy = "single_player_only"
close_on_esc = true
open_input = "market"

[root]
like = "optionsmain"

[[control]]
tag = "LBL_TITLE"
part = "optionsmain:LBL_TITLE"

[[control]]
tag = "LBL_CREDITS"
part = "optsound:LBL_MUSIC"
left = 440
top = 108
width = 270
bind_text = "mod:my-mod:credits"

[[control]]
tag = "LB_GOODS"
part = "saveload:LB_GAMES"
left = 78
top = 134
width = 640
height = 364
component = "list_table"
options = { table = "goods", columns = [{ width = 3 }, { width = 1, align = "right" }] }

[[control]]
tag = "BTN_BUY"
part = "optionsmain:BTN_BACK"
left = 280
top = 516
text = "Buy"
on_press = "@screen:press:1"

[[control]]
tag = "BTN_BACK"
part = "optionsmain:BTN_BACK"
left = 500
top = 516
text = "Close"
on_press = "@screen:close"
```

The table `[screen]` has these fields. All of them can be left out.

| Field | Values | What it does |
|---|---|---|
| `title` | a text | The label `LBL_TITLE` shows it, unless the file gives that label words of its own. |
| `cursor` | `free`, `locked`, `free_rmb_look` | With `free` the player has the mouse pointer. This is the default. With `locked` there is no pointer, and the camera stays still. With `free_rmb_look` the player turns the camera while they hold the right mouse button. |
| `pause_policy` | `none`, `single_player_only`, `host_pause` | What happens to the game behind the screen. See the next section. The default is `single_player_only`. |
| `close_on_esc` | `true`, `false` | Whether the Escape key closes the screen. The default is `true`. With `false` the mod hears a press of the button `back`. A second press of the key within 2 seconds closes the screen anyway, so no fault of a mod can hold a player there. |
| `open_input` | the name of an input | The key of `[inputs.<name>]` in `mod.toml` opens the screen. The example below shows such an input. |
| `id` | `my-mod:market` | The mod and the name of the file. `kjk mod check` complains when it says something else. |

The rest of the file is a layout. `docs/UI-LAYOUTS.md` describes the controls, and
`docs/UI-COMPONENTS.md` describes `list_table`. A screen has a layout of its own, so it cannot use
`override`.

An input that opens a screen looks like this in `mod.toml`. It needs `kind = "action"` and a number
as `tag`. The key opens the screen and does nothing else.

```toml
[capabilities]
inputs = true

[inputs.market]
name = "Market"
default_key = "Shift+KeyM"
kind = "action"
tag = 1
```

`kjk mod check` reads every file in `ui/screens/`. It names the file and the control of each
mistake.

## What happens to the game behind the screen

| `pause_policy` | The player plays alone | Several players |
|---|---|---|
| `none` | The game goes on. | The game goes on. |
| `single_player_only` | The game stops. | The game goes on. |
| `host_pause` | The game stops. | When the host opens the screen, the game stops for everybody. It goes on when the host closes the screen. When another player opens the screen, the game goes on. |

While the game stops, no time goes by. The systems of mods (`[wasm.system]`) do not run, and a
timer does not go on. The mod still hears what the players do on their screens, and its pages and
values still arrive. Trades and other requests also happen. Something that takes longer than one
tick goes on when the game goes on.

## Opening and closing a screen

| In a script | In a module (`mod_abi::screens::sim_screens`) | What it does |
|---|---|---|
| `open_screen(who, name)` or `open_screen(who, name, about)` | `open(who, name, about)` | Opens a screen for the player of the character `who`. `about` is an object that the screen belongs to, such as a terminal. The mod gets it back with every event of the screen. |
| `close_screen(who)` | `close(who)` | Closes the screen of the mod that this player has open. |
| `list_viewers(name)` | `viewers(name, buffer)` | The players who have the screen open now. Each one has `who` and `about`. |

A name such as `market` is a screen of the mod itself. `other-mod:market` is a screen of another
mod. A player has at most one screen of a mod open. When a second one opens, the first one closes.

A placeable or a character can open a screen as well. The game sends the event `object.used` when a
player uses a placeable or speaks to a character. Its `tag` says which one it was. This script opens
the screen `market` at every placeable with the tag `market_terminal`.

```rhai
fn on_event(ctx) {
    if ctx.topic == "object.used" && ctx.data.tag == "market_terminal" {
        open_screen(ctx.actors[0], "market", ctx.actors[1]);
    }
}
```

`mod.toml` names the event with `"object.used" = true` under `[events.subscribe]`. Doors do not send
this event. A container sends it only when it has a script for its use.

A script of KOTOR 2 can open a screen too, for example from a conversation or a computer. The
functions are `OpenModScreen` and `CloseModScreen` (`vehicle-scripts.md`).

## Values

A label shows a value of the mod with `bind_text = "mod:<id of the mod>:<key>"`. The mod sends the
value to one player.

```rhai
set_screen_value(who, "credits", 1250);
set_screen_value(who, "said", "You have too few credits.");
```

In a module the function is `set_value(who, key, value)`. A value is a text, a whole number, a
decimal number, or true or false. The game forgets the values when the screen closes. The mod
therefore sends them when it hears `screen.opened`. Until the value comes, the label is empty. With
the field `text` in the file it shows that text until then.

## Tables

A list with `component = "list_table"` shows the table that `table` names. `columns` says how wide
each column is. The widths are shares, so a column with `width = 2` is twice as wide as one with
`width = 1`. `align` is `left`, `center` or `right`.

A table can have 100,000 rows, and a list shows perhaps 12 of them. The game asks for 20 rows at a
time, a little before the player sees them. The mod hears `screen.page.asked` and answers with a
page.

```rhai
fn on_event(ctx) {
    let who = ctx.actors[0];
    if ctx.topic == "screen.page.asked" {
        let first = parse_int(ctx.data.first);
        let rows = [];
        for number in first..min(first + parse_int(ctx.data.rows), GOODS.len()) {
            let good = GOODS[number];
            rows.push(#{ key: number, cells: [good.name, good.price] });
        }
        send_page(who, #{ table: "goods", first: first, total: GOODS.len(), rows: rows });
    }
}
```

- `first` is the number of the first row of the page, counted from 0.
- `total` is the number of rows of the whole table. When it becomes smaller, the rows after it
  disappear.
- `key` is a number that the mod chooses for the row. It comes back when the player chooses the
  row.
- A cell is a text, a whole number, a decimal number, `()` for nothing, `#{ icon: "ip_spice" }`
  for a picture, or `#{ line: 1234 }` for a text of the game in the language of the player.

A module writes a page with `PageWriter` and sends it with `send_page(who, page.finish())`.

A mod can also send a page that nobody asked for. When its numbers change by themselves, it asks
for the players with `list_viewers` and sends them new rows. The new rows take the place of the
old ones with the same numbers.

When the player looks at other rows and no page comes, the game asks again after 1 second.

## What the mod hears

The mod needs these events under `[events.subscribe]`. `"screen.*" = true` takes all of them. Only
the mod that has the screen receives them. The first actor is the character of the player, and the
second one is what `open_screen` got as `about`. Every event has the id of the mod as `mod`.

| Event | Facts | When it comes |
|---|---|---|
| `screen.opened` | `mod`, `screen` | The player has the screen open. |
| `screen.closed` | `mod`, `screen` | The player does not have the screen open any more. It does not come when the player leaves the game or when a save is loaded. |
| `screen.page.asked` | `mod`, `screen`, `table`, `first`, `rows` | The player sees rows that the game does not have yet. |
| `screen.pressed` | `mod`, `screen`, `control`, `number`, and with a chosen row `table` and `key` | The player pressed a button or chose a row. |

`control` is the `tag` of the button or of the list. With a button, `table` and `key` tell which row
is chosen in the list that the player used last.

`on_press` of a button says what a press does.

| `on_press` | What it does |
|---|---|
| nothing, or `@screen:press` | The mod hears `screen.pressed` with the number 0. |
| `@screen:press:3` | The mod hears `screen.pressed` with the number 3. |
| `@screen:close` | The screen closes, and the mod hears `screen.closed`. |
| `view:<name>:<number>` | The view modules get the event `<name>` with the number. A list gives them the number of the row instead. The host hears nothing. |
| `<id of the mod>:<input>` | The game acts as if the player had pressed the key of that input. |

The player can change the game's files, so a mod does not trust what it hears. The script of a shop
checks the price and the credits itself.

## Screens in a view module

A view module (`[view_wasm]`) runs on the computer of the player. It can open the screens of its mod
and fill tables with what it knows, for example the settings of the mod. The functions are in
`mod_abi::screens::view_screens`.

| Function | What it does |
|---|---|
| `open(name)`, `close()` | Opens or closes a screen of the mod itself. The host hears of it. |
| `open_one(buffer)` | The name of the mod's screen that is open. |
| `set_len(table, rows)` | How many rows the table has, up to 4,096. Call it before the two functions below. They leave out a row past the end without an error. |
| `set_key(table, row, key)` | The key of a row. |
| `set_cell(table, (row, column), cell)` | What a cell shows. It cannot be a text of the game by its number. |
| `table(name)` | How many rows a table has, which rows the player sees, and which one is chosen. |

A table that a view module fills never asks the host for rows, and it stays when the screen closes.
A view module can fill at most 4,096 rows, and it can make 1,024 changes in a frame. A page of 20
rows with 12 cells and a key each has 260 changes. The functions answer with an error when a table or
the number of a row is past these limits.

## Limits

| What | Limit |
|---|---|
| The name of a table, a value, a button or a list | 48 bytes |
| Rows of a table | 100,000 |
| Rows of a table that a view module fills | 4,096 |
| Rows of a page | 64 |
| Bytes of a page | 8,192 |
| Cells of a row | 12 |
| The text of a cell | 128 bytes |
| The name of a picture | 16 bytes |
| Tables of a mod on a player's computer | 32 |
| Pages and values for one player in a tick | 32,768 bytes in all |
| Presses and requests of one player that the host takes in a tick | 16 |

When a request cannot be carried out, the mod hears `change.refused` with the change `screen`. The
fact `request` is `open`, `close`, `value` or `page`.

| `reason` | Meaning |
|---|---|
| `player` | No player plays this character. |
| `name` | No mod of the profile has the name in front of the `:`. |
| `full` | The player already got 32,768 bytes in this tick. Send the page in the next tick. |

A page for a player who closed the screen in the meantime is dropped, and the mod hears nothing. A
screen without a file shows nothing. The log of the game then names the screen.
