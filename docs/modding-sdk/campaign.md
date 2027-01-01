# Tables, trades and the campaign's clock

This guide is for mods that work on a whole campaign, for example an economy, guilds with their
own money, or groups of enemies that appear. It describes the parts that scripts
(`tier2-spec.md`) and WebAssembly modules (`tier3-spec.md`) share.

- Campaign tables keep many rows in the save.
- A mod can read what characters and stores have, and ask for trades.
- A mod can read the campaign's clock, quests and places. It can ask for creatures, for a new
  stage of a quest, and for a skip of time.
- A project can decide who owns the credits and who approves trades.

The sample `samples/mods/dynamic-economy` uses most of it.

## A mod asks and the game decides

A mod never writes into the game's memory. It reads, and it asks for changes. The game carries
the changes out at the end of the tick, one after the other, and checks each one before.

- Changes of the mod's own tables and values happen at once.
- A trade is answered with the event `trade.accepted` or `trade.refused` in a later tick. Only
  the mod that asked receives it.
- Every other change simply happens. When it cannot happen, the mod receives the event
  `change.refused`.
- One mod can ask for at most 64 changes in a tick.
- When a function of the mod fails, nothing that it asked for happens.

The mod has to list these topics under `[events.subscribe]` to hear the answers.

| Topic | Facts |
|---|---|
| `trade.accepted` | `mod`, and `number`, which is the mod's own number for the trade |
| `trade.refused` | `mod`, `number`, `reason` |
| `change.refused` | `mod`, `change`, `reason`. When `change` is `vehicle`, `faction`, `interact` or `screen`, there is also `request`. A new vehicle and a new object also have `key`. |

`change` is `stock`, `time`, `quest`, `encounter`, `despawn`, `vehicle`, `faction`, `interact` or
`screen`. `factions.md`, `interactions.md` and `screens.md` describe the changes of factions,
characters and screens, and their reasons. The fact `request` says more exactly what the mod
wanted.

For `faction` it is `reputation`, `pardon`, `relation`, `join`, `rank`, `leave`, `agreement`,
`end`, `wanted`, `group`, `help`, `safe_zone`, `protect`, `disguise`, `create` or `remove`. For
`interact` it is `paired_action`, `release`, `unconscious`, `wake`, `stealth`, `noise` or `blow`.
For `screen` it is `open`, `close`, `value` or `page`. The event names the character that the
change is about, when there is one.

For `vehicle` it is `stat`, `hull`, `part`, `switch`, `refit`, `pilot`,
`order`, `create`, `create_object`, `remove`, `seat`, `unseat`, `crew_skill`, `gunner`, `lock`, `cargo`, `dock`, `undock` or
`travel`, and the event names the vehicle or the character. `reason` is one of these words.

| Word | Meaning |
|---|---|
| `actor` | The character who acts does not exist or is dead. |
| `money` | A purse has too little money. |
| `items` | Somebody has too few of an item. |
| `holder` | An owner does not exist in this area, or cannot have items. A creature that shall disappear was not made by this mod. |
| `template` | The area does not know the item or the creature. |
| `full` | There is no room for more, or the number is too large. |
| `parts` | A trade has no parts, or more than 16. |
| `time` | The project did not approve the trade in time. |
| `rules` | The project does not allow it. |
| `players` | The players are in several areas. |
| `name` | The mod declares no encounter with this name, or a name is wrong. |
| `vehicle` | The vehicle does not exist in an area that is awake, it cannot do this, or it was not made by this mod. |
| `part` | The vehicle has no such hardpoint, or the part does not fit. |
| `seat` | The seat is taken or does not exist, or the character sits in no seat. |
| `room` | There is no free place. |
| `range` | No port is within reach, or the ship is badly placed. |
| `not_now` | The vehicle or the character is doing something else, or the change makes no sense now. |
| `place` | The star system, the planet, the station or the landing area does not exist. |
| `too_close`, `too_far` | The ship is too close to something, or too far away, for this journey. |
| `no_way`, `no_drive` | No way leads there, or the ship has no jump drive that works. |

A project that approves trades itself can also give words of its own.

### How much a campaign has room for

A mod that makes more and more of something would fill the memory of the host and the save. So the
game refuses a request with the word `full` when the campaign has as many of these already.

| What | The most |
|---|---|
| Trades of one mod that wait for the approval of the project | 256 |
| Purses, without those of characters that the game itself keeps | 16,384 |
| Items that do not stack, from one part of a trade | 1,024 |
| Items in the campaign. A stack counts as one item. | 65,536 |
| Quests in the journal | 4,096 |

An empty purse does not count when it belongs to a group, a faction, the world or a character who
is not in the area. So a mod that no longer needs such a purse can empty it to make room. What is
there already can still change when a limit is reached.

## Tables

A mod declares each table in `mod.toml`. A table is a part of the save, and other mods cannot
read it.

```toml
[tables.markets]
key = "u64"
value = "fixed:20"
max_rows = 20
schema_version = 1
```

| Key | Meaning |
|---|---|
| `key` | `"u64"` for whole numbers, or `"str32"` or `"str64"` for texts of at most 32 or 64 bytes. |
| `value` | `"fixed:20"` when every value has 20 bytes, or `"var:200"` when a value has at most 200 bytes. The most is 1,024. |
| `max_rows` | The most rows. A new row is refused when the table is full. |
| `schema_version` | A number that goes up when the meaning of the rows changes. It can be left out. |

A name has 1 to 32 small letters, digits and underscores. A mod can have 32 tables.

The game reserves the largest size that a table can have, which is `max_rows` times the longest
key and the longest value. All tables of one mod can have 4 MiB, and all tables of a profile 32
MiB. A mod above the limit is refused, and the message names the largest table.

The rows are sorted by their keys. Numbers are sorted by their value and texts by their bytes. A
scan reads the rows in this order from a given key on.

The rows stay on the host. The other players' games never receive them, so a large table sends
nothing over the network in co-op.

**A newer version of the mod.** When a save was made with a lower `schema_version`, the game
calls the mod's function for older saves (`on_save_upgrade` in a script,
`kjk_on_save_upgrade` in a module). The function can read and change the values and the tables.
After it the game drops rows that no longer fit the declaration. The version of a mod is the
highest number of `[mod].schema_version` and of its tables.

**A save without the mod.** The rows of a mod that is not in the profile stay in the save. They
are there again when the mod comes back. `kjk save inspect` lists the tables of a save.

**A server with several universes.** The tables and the values of a mod stay in their universe
when a character flies to another one ([`docs/SERVER.md`](../SERVER.md)). Store what has to go with the
character in a component with `lifetime = "game"` ([`MODS.md`](../MODS.md)).

## Owners

A mod names an owner in one of these ways.

| Owner | In a script | In a module |
|---|---|---|
| A character, a store or a chest | its number | `Owner::Holder(number)` |
| The same by its permanent number | `"character:" + permanent_id(who)` | `Owner::Character(permanent_id)` |
| The party, which is group 0 | `"party"` | `Owner::PARTY` |
| Another group of players | `"group:2"` | `Owner::Group(2)` |
| A faction or a guild | `"faction:exchange"` | `Owner::Faction(name_number("exchange"))` |
| Everybody | `"world"` | `Owner::World` |

A faction that has a record is written with its whole id, such as `"faction:city:faction/watch"`.

Each owner has a purse for each currency. The game's own money has the name `credits`. A mod can
use other names, and a purse that nobody used is empty.

Characters, stores, chests and the party can have items. Another group can have items when the
items of the project belong to groups and a mod made a group before. Everybody (`"world"`) can have
items when they belong to the world.

A character of a player stands for the right purse and for the right pack. The credits can belong to
the group of the player, to the character or to everybody, as the project says (see "The rules of
a project"). A mod that names the character of the buyer works in all of these games.

### Who can take money

A mod's trade can usually take money from every purse, and the mod decides for whom it does that.
A project can set a rule for all mods with the key `purse_rank` in `[session]`.

```toml
[session]
purse_rank = 3
```

With this line, the game looks at the character who makes the trade (`actor`). A trade that takes
money from the purse of a faction needs a character who is a member of that faction and has at
least rank 3. A trade that takes money from the purse of a group needs a character who belongs to
that group. The game refuses every other trade of this kind, and the mod hears the reason
`rules`. Everybody can still put money into these purses.

The rule does not look at the purse of a ship's crew. A mod that gives a crew such a purse has to
check by itself who belongs to the crew.

### Permanent numbers

The number of a character counts in one running world. `permanent_id(who)` gives a second number,
which the character keeps for good. No other character, ship or thing ever gets the same one, and
this is also so on a server that runs several worlds next to each other. Use it when a mod
writes something down that is read much later, such as a log, a list of members or a debt. Both
functions belong to `kjk.interop@1`.

| In a script | In a module | What it does |
|---|---|---|
| `permanent_id(who)` | `interop::permanent_id(who)` | Gives the permanent number of a character, a ship or a thing. |
| `entity_of(number)` | `interop::entity_of(number)` | Gives the number that belongs to a permanent one. It does not say whether the character is here. A script gets `()` when the number belongs to no character, ship or thing. |

A trade can name an owner by the permanent number. When the character is in this area, or belongs
to the party, the trade works as with the usual number. Otherwise only money can go to the
character or come from them. That money waits in a purse of its own. As soon as the character is
in an area that runs, the money goes into the character's usual purse.

```rhai
// Pays the hunter who took the job, wherever they are now.
request_trade(7, ctx.actors[0], [#{ to: "character:" + job.hunter, credits: 500 }]);
```

The money waits in the world in which the mod paid it. A character who left for another world of
the same server gets it when they come back.

## Trades

A trade has a number that the mod chooses, a character who acts, and 1 to 16 parts. A part moves
money or items from one owner to another. A part without `from` creates something new. A part
without `to` takes something away.

```rhai
// The guild sells a blade from its chest.
request_trade(1, buyer, [
    #{ from: buyer, to: "faction:guild", credits: 200 },
    #{ from: chest, to: buyer, item: "g_w_vbroswrd01" },
]);
```

- All parts happen or none of them.
- Everything that the trade takes must be there before the trade. Money that one part of the
  trade brings cannot pay for another part of the same trade. Such a deal needs two trades.
- The character who acts must live and be in this area.
- An item that somebody wears or holds in a hand stays where it is. Only items in a pack count.

## Prices

A module can change what stores ask for and pay. Its function `kjk_price_quote` is described in
`docs/WASM.md`. A script cannot do this.

A script or a module can change the stock of a store. A change of the stock that takes away more
than the store has takes everything.

## The campaign's clock

The clock counts the time that the players played, in milliseconds. It also counts time that
was skipped, for example when the party rested. One second of play is one second of the clock.

A skip has at most 30 days. Every mod can hear it as the event `clock.skipped`, which has the
fact `seconds`. A module with a system can also catch up in several calls
(`tier3-spec.md`, "Systems").

- The console command `skiptime 480` asks for 8 hours.
- In co-op the clock goes forward only when the host asks for it too. When the players are in
  several areas, one player in each area has to ask for it. All of them have to ask within the
  same 60 seconds. The shortest of the times counts.
- When a mod asks for a skip while the players are in several areas, the skip is refused with
  the word `players`.

## Creatures

A mod declares groups of creatures. It can bring such a group near a character.

```toml
[encounters.ambush]
creatures = { g_assassindrd01 = 2, g_bandit01 = 3 }
range_m = 12.0
```

`creatures` lists the templates and how many of each appear. An encounter has at most 32
creatures of at most 16 kinds. `range_m` is the largest distance to the character, from 1 to 100
metres, and 10 metres when it is left out.

- The creatures get their equipment and their scripts as in the game.
- At most 32 living creatures of mods can be in one area.
- A mod can take away only the creatures that it brought.
- The game loads the models of these creatures together with the area, so that nothing stops
  when they appear.

## The rules of a project

One mod of a profile can decide how a session works. Such a mod is usually the main mod of a
project, such as a server.

```toml
[session]
clock = "free"
trade_approval_s = 30

[session.belongs_to]
credits = "character"
items = "group"
experience = "group"
reputation = "group"
quests = "world"
```

| Key | Values | Meaning |
|---|---|---|
| `clock` | `"free"`, `"agreed"` or `"fixed"` | With `"free"` the clock moves forward when the host and somebody in each other place with players want to wait. With `"agreed"` somebody in each group of players has to want it, and a player without a group counts as a group. With `"fixed"` nobody can move the clock forward. |
| `trade_approval_s` | 1 to 600 | The project approves the trades of mods itself, and a trade waits this many seconds for the answer. |
| `credits` | `"group"`, `"character"` or `"world"` | With `"group"` the players of a group share one purse. With `"character"` each player has credits of their own. With `"world"` everybody in the universe shares one purse. The default is `"group"`. |
| `items`, `experience` | `"group"`, `"character"` or `"world"` | The same for the items and for the experience. The default is `"group"`. |
| `reputation` | `"group"`, `"character"` or `"world"` | Whose fame and infamy count for a player's character. `factions.md` describes it, together with the keys `players` and `attack_mark_s`. |
| `quests` | `"world"` | There is no other choice yet. |
| `seats` | 1 to 64 | The most players in one world. Without this key it is 3, or 6 with `guests = "character"`. |
| `guests` | `"companion"`, `"character"` or `"nobody"` | A player who joins plays one of the companions, or a character of their own. With `"nobody"` no player can join. The default is `"companion"`. See "Characters of the guests". |
| `conversations` | `"gather"`, `"stop_place"` or `"private"` | With `"gather"` the others play on while one player talks, and some conversations gather the party, as in KOTOR. With `"stop_place"` the place stands still until the conversation ends. With `"private"` nobody is gathered. The default is `"gather"`. |
| `pause` | `"anyone"`, `"host"` or `"nobody"` | Who can pause the game for everybody. The default is `"anyone"`. |
| `defeat` | `"load_save"`, `"safe_place"` or `"script"` | What happens when nobody of a group of players stands any more. The players choose a save, or the characters wake up at a safe place, or a mod decides. The default is `"load_save"`. |
| `absent` | `"stays"`, `"disappears"`, `"sleeps_aboard"` or `"companion"` | What happens to the character of a player who is away. It stands where it was, or it is gone, or it sleeps aboard its ship, or it follows its group as a companion. The default is `"stays"`. See "Players who are away". |
| `new_module` | `"everybody"`, `"place"` or `"group"` | Whom the script function `StartNewModule` moves, and who goes along when a player walks through a door that leads to another area. The default is `"everybody"`, as in KOTOR. On `kjk-server` it means the same as `"group"`. |
| `save_every_min` | 1 to 1,440 | The host saves the world by itself after this many minutes of play. This also works while the player's ship flies in space. During a fight, a jump or a landing the save waits until this is over. A player who turned the autosave off in the options turned this off too. |
| `helpers` | `"free"`, `"joins"` or `"refused"` | What happens when a third character heals or helps one side of a duel or a war. Nothing happens, or the helper joins that side, or the help is refused. The default is `"free"`. `factions.md` explains it under "Helpers". |
| `purse_rank` | 0 to 32,767 | Only a member of a faction who has this rank or a higher one can take money from the faction's purse. "Who can take money" explains it. |
| `agreements` | `"asked"` or `"free"` | With `"asked"` the players of both sides have to accept a duel or a war before it starts. The default is `"asked"`. |

A character from another world can only come in when the project has this section. It says what the
character may bring along.

```toml
[session.newcomers]
items = false
credits = 500
```

| Key | Meaning |
|---|---|
| `items` | With `true` the character brings what it wears and carries. Things that belong to a story stay behind. Without this key it brings nothing. |
| `credits` | The most credits that the character brings, from 0 to 1,000,000,000. Without this key it brings none. |

Without this section the party shares its credits, its items and its experience as in KOTOR, and
the game approves each trade that is possible. Two mods with `[session]` cannot be in one profile,
and the message names both.

When the credits belong to the characters, each new player begins with nothing, and the first
player keeps what the party had. The credits belong to the player's seat. Another player who
takes the seat later also gets its credits. All of this is the same in space and in other areas
without scripts of a game.

### Things of a group

With `"group"` the players of one group share a purse, a pack or their experience. All players are
in group 0 at first, which is the party. So they share everything until a mod puts somebody into
another group with `set_group` (`factions.md`, "Groups of players"). From then on each group has
its own things. The components and the chemicals for the workbench are in the pack of the group.

The stores, the workbench, pazaak, the containers, the scripts of the game, the trades of mods and
the screens all use the things of the player's group.

| What happens | What becomes of the things |
|---|---|
| A player is in no other group. | The player is in group 0 and uses the things of the party. |
| A player joins a group. | The player brings nothing along, and uses the things of the group from then on. |
| A player leaves a group, and another player is still in it. | The player takes nothing along. |
| The last player leaves a group. | The player takes all money, items, components and chemicals of the group along into the new group. This is also true for the party. |
| A player leaves the game. | The player stays in the group. The things of the group stay too, also when nobody else is in the group. The player finds them again. |
| Somebody pays money to a group without players. | The money waits until somebody joins the group. Items wait in the same way. |

- **Experience.** It is never added up. When a player joins a group, the group has the experience of
  the old group or of the new one, whichever is higher. A new group therefore begins with the
  experience that its first player had. When a player defeats an enemy or uses a skill, only the
  group of that player gets the experience for it. Experience from a quest or from a script goes to
  each group with a player in the area, and each of these groups gets all of it once.
- **Companions.** A companion uses the things of the first player's group.
- **Two players at the same time.** Two players of a group can spend from their purse in the same
  tick, also in different areas. When there is not enough for both, one of them pays and the other
  one is told that the credits are missing.
- **Another universe.** When a player goes to another universe of a server, the same rule counts as
  for leaving a group. The last player of the group in the old universe takes its things along. They
  go to the group with the same number in the new universe. When other players are in that group,
  both groups then share everything.
- **An older save.** A save can have groups from a time when all players still shared one purse. The
  purse, the pack, the components and the chemicals then go to the group of the first player. Every
  group keeps the experience that the party had.

A mod that wants to divide the money of a group does so with a trade before a player leaves. A
trade can move money from `"group:2"` to `"party"`, for example.

### Things of everybody

With `"world"` all players of the universe share a purse, a pack or their experience, whatever their
groups are. A mod can call the owner `"world"` or `"party"`, and both are the same purse then. When
a player goes to another universe, the things stay. The experience of the other universe rises to
that of the player when it was lower.

### Another rule for an older save

A project can change these rules later. When the save is loaded, everything goes to the new owners.

| The old rule | The new rule | Who gets the things |
|---|---|---|
| `"world"`, or the party before there were groups | `"group"` | The group of the first player |
| `"world"` or the party | `"character"` | The first player |
| `"group"` | `"character"` | The first player of each group |
| `"character"` | `"group"` | The group of each character |
| `"group"` or `"character"` | `"world"` | Everybody together |

The first player is the one with the lowest seat. Money and items are added up. Of the experience,
the highest number counts.

### Items and experience of each character

- **Items.** With `items = "character"` each player's character has a pack of its own. What a
  player finds, buys or makes goes into that pack. A player sells, wears and uses only what is in
  it. The components and the chemicals for the workbench are also in the pack.
- **Scripts of the game.** A script of KOTOR that asks for an item of the player looks into the
  pack of the character that it asks about. An item that a trade of a mod gives to the group
  goes to the first player.
- **Experience.** With `experience = "character"` each player's character has its own
  experience. When somebody earns experience, every player of the same group whose character is
  in the area gets all of it.
- **Companions.** A companion that nobody plays uses the pack, the credits and the experience of
  the first player. Only the first player can change what such a companion wears.

### Characters of the guests

With `guests = "character"` no guest plays a companion. Each guest has a character of their own,
and the character stays in the world of the host.

- A guest who has no character yet flies a remote droid. After 2 seconds a screen asks who the guest
  wants to be. When the guest closes this screen without a choice, it opens again after 20 seconds.
- The guest makes a new character. When the project has `[session.newcomers]`, the guest can also
  choose one of their own saves. The main character of that save then comes into the world.
- The character appears beside the first player who stands in the area. It waits while somebody
  fights and while all players sit in ships or vehicles.
- A new character has the level that the experience of the party allows. With
  `experience = "character"` it begins without experience.
- A character from another world keeps its looks, its class, its levels, its feats, its powers and its
  experience. When the characters share their experience, it can still take the levels that the
  experience of the party allows.
- The reputation of the character, its ship and what mods remember about it stay in the other world.
- The character has to come from the same game. A character of KOTOR cannot come into a world of
  KOTOR 2.
- The game of the host trusts the save of the guest. It checks that the classes exist and that the
  level is allowed, but it does not check how the character got them.

The seat of such a guest is kept for good. The guest gets the same character back on the next day,
also when the host has started the game again from a save. The guest's computer remembers the
seat for each host. A guest who joined with a join code has no such memory, and gets a free seat.
When all seats are kept for others, a new guest reads that the seats are taken.

### Players who are away

A player is away when the player's computer has sent nothing for 60 seconds. This number is
`party.seats.keep_ms` in the rules. The character of such a player finishes a fight first. Then
the rule `absent` says what happens.

| `absent` | What happens to the character |
|---|---|
| `"stays"` | It stands where it was. |
| `"disappears"` | It is gone from the area. |
| `"sleeps_aboard"` | It sits down in a free seat of the closest ship in the same place, but never in the seat of the pilot. It takes the seat of a copilot only when no other seat is free. A character that is inside of a ship stays there. When there is no such ship, the character is gone from the area. |
| `"companion"` | The game plays it. It follows a player of its own group and fights beside this player, as a companion does. |

- When the player comes back, the character is there again at the place where it is then.
- A character that sits in a ship or a vehicle keeps its seat, whatever the rule says.
- A conversation, a trade or a pazaak match of the player ends when the character steps aside.
- An area with such a character stays loaded, also when no other player is in it.
- The rule does nothing for a player who plays alone.

### Pauses and conversations

- With `pause = "host"` only the player whose computer runs the game can pause it and end a
  pause. On a server without such a player nobody can.
- With `pause = "nobody"` the game goes on while a player reads the menu.
- A player who is not allowed to pause gets a message that says so. The rule is only for players.
  A mod can still stop the time.
- With `conversations = "stop_place"` only the area of the conversation stands still. The other
  players in that area cannot move either. The areas of the other players go on.

### Defeat

A group of players is defeated when nobody of the group stands any more, wherever its members
are. The companions belong to the group of the first player.

- With `"load_save"` the game is over when nobody of the whole party stands, as in KOTOR.
- With `"safe_place"` the characters lie where they fell for 5 seconds. Then they wake at the
  place where the area begins, with half of their vitality. A character aboard a ship or a
  vehicle wakes where it lies.
- With `"script"` the characters lie there until a mod wakes them with `wake_actor`. When a mod
  has woken one of them, that character can revive the others.
- In each case a mod hears of the defeat as the event `relation.group.defeated`. With
  `"load_save"` there is no such event.

The rules `downed.waking.wait_ms` and `downed.waking.vitality_percent` have the two numbers, and
a mod can change them.

### Approving trades in a program of your own

A project with a program of its own can approve trades in Rust, for example with a database. It
implements `sim_core::campaign::TradeApprover` and calls
`sim::set_trade_approver` once when the program starts.

- `ask` receives a trade and its number. It answers yes, no with a word, or later.
- `answers` gives the answers that came in the meantime.
- What the trade takes is set aside while it waits. A refusal gives everything back.
- The area of a creature or a store can stop running while its trade waits, because all players
  left it. The creature gets its money as soon as the area runs again. Its items are in its hands
  at once.
- After `trade_approval_s` seconds without an answer the trade is refused with the word `time`.
- After a save is loaded, the game asks again about the trades that still waited. An approver
  must therefore accept the same question twice.
- The game never asks from inside the simulation. The answers are a part of the recording, so a
  replay needs no database.

A profile with `trade_approval_s` in a program without an approver refuses every trade of a mod
when its time is over.

The sample `samples/projects/settlers` has a server program with an approver, which writes every
trade into a file. The other three projects in [`samples/projects`](../../samples/projects/README.md)
have different rules in `[session]`.
