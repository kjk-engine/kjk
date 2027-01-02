# A server without a window

`kjk-server` runs a world for a group of friends or for many players, and it draws nothing. A
server has one or more universes. Each universe has its own star systems and saves itself. It can
run in a process of its own. A ship that jumps to a star system of another universe goes to the other
process, and the players on board follow it.

The code is the crate `kjk_server`. `docs/NET.md` describes the network between the players
and the host, how a ship goes to another server and how a universe is saved.

## A server for a group of friends

One settings file and one command are enough for a group of friends. The server runs on a second
computer or on a rented one, and it goes on when nobody plays. This is the settings file of the
sample project [`samples/projects/wayfarers`](../samples/projects/wayfarers/README.md):

```toml
mods = [".", "rules/server"]
folder = "../wayfarers-saves"
secret = "write your own words here"
directory = "127.0.0.1:9300"

[[universes]]
planet = "wayfarers:body/wick"
listen = "0.0.0.0:9301"
address = "127.0.0.1:9301"
```

```sh
kjk-server check samples/projects/wayfarers/server.toml
kjk-server run samples/projects/wayfarers/server.toml
```

`check` reads the settings and the mods, says what is wrong with them and ends. `run` runs the whole
server in one process until you press Ctrl+C. The friends join with `kjk join` and the address of the
computer, such as `kjk join 203.0.113.5:9301`. Their profiles need the same mods. A server without
`mods` has the star systems of kjk and of KOTOR 1, and the friends then need no mods.

- **Travel.** The friends do not have to stay together. Each of them can be on another planet, in a
  ship or in space. By itself the server has enough places for all of its players, even when each
  of them is alone in a ship. More places at the same time need a faster computer. The setting
  `cells` limits them, and the section about the settings says what happens then.
- **Saves.** The server saves the universe every 30 seconds (`save_every_s`) and when it stops. A
  trade or a docking is saved at once. When the server starts again, everybody has the same
  character at the same place. There is only this one save. Nobody can load an older one.
- **Rules.** The section `[session]` of a mod decides whose purse the credits go into, whether
  somebody can pause and what a defeat means ([`modding-sdk/campaign.md`](modding-sdk/campaign.md)).
- **The network.** Only the port in `listen` has to be reachable from outside, over UDP. The address
  in `directory` is for the server alone.

This server does not play the story of KOTOR. For the story one of the friends hosts the game with
`kjk host` ([`COOP.md`](COOP.md)). `kjk host --headless --seconds N` is for measurements. It has a
single area, saves nothing and ends after N seconds.

## A server with several processes

A larger server runs each universe in a process of its own, also on several computers. When one
process crashes, the others go on. All processes read the same settings file. This one has two
universes on one computer:

```toml
folder = "saves"
secret = "write your own words here"
directory = "127.0.0.1:7400"

[[universes]]
planet = "kjk.space:body/dantooine"
systems = ["kjk.space:system/dantooine"]
listen = "0.0.0.0:7401"
address = "203.0.113.5:7401"

[[universes]]
planet = "kjk.space:body/tatooine"
systems = ["kjk.space:system/tatooine"]
listen = "0.0.0.0:7402"
address = "203.0.113.5:7402"
```

Each command runs until you stop it, so each one needs its own terminal or service:

```sh
kjk-server check server.toml
kjk-server directory server.toml
kjk-server universe 0 server.toml
kjk-server universe 1 server.toml
```

The directory tells the
processes where the others are. It also tells them the current tick of the whole server, so the
time is the same in all universes. Ctrl+C stops a process. A universe is saved before its process
ends.

## Settings

A server needs the settings `folder`, `secret` and `directory`, and at least one table
`[[universes]]`. All other settings can be left out, and then the usual value counts.

| Setting | Usual value | What it does |
|---|---|---|
| `folder` | required | The folder of the saves. All processes have to reach it. A path begins at the folder of the settings file. |
| `secret` | required | The processes of the server know each other by it. It needs at least 16 letters. |
| `directory` | required | The address where the directory waits for the processes. |
| `seats` | 32 | How many players a universe can have, from 1 to 64. |
| `cells` | 4 for each seat and 1 more, and at least 16 | How many cells of a universe can run at the same time, from 4 to 257. A cell is an area, a part of space or the room inside a ship. A server with 32 seats has 129. No player needs more than 4 cells at once. With a smaller number the players of a server that has spread out can wait at doors, and some of them cannot stand up from the seats of their ships until a room is free. |
| `traffic` | true | Whether traders, raiders and patrols fly about. |
| `ship` | `kjk.vehicles:vehicle/courier` | The record of the ships that stand in the port where new players begin. |
| `ships` | 4 | How many of them stand there, from 0 to 64. |
| `password` | none | Players have to know it. Without this setting they need no password. |
| `player_kb_s` | 0 | The most that each player is sent, in thousands of bytes per second. With 0 there is no limit. A limit is a number from 10 to 100,000. Under a limit the ships that a player only sees move less smoothly, before anything else changes. A fight of 64 ships should have 100 or more. |
| `hide_unknown_ships` | true | A player in space is sent only the ships that the sensors of the player's side have found, so a changed game cannot show the others. With `false` a player is sent every ship in range. See "Ships that the sensors have not found" below. |
| `build` | the commit | Players have to have a game with this build name. Without the setting it is the commit from which `kjk-server` was built. A game that was built from the same commit can join. |
| `kotor1`, `kotor2` | none | The folders of KOTOR 1 and KOTOR 2. With them ships can land in areas of KOTOR 1, or in those of KOTOR 2 when the mods are for KOTOR 2. A server needs both folders or none. The section about the world says more. |
| `mods` | none | A list of mods. Each one is a folder with a `mod.toml` or a packed mod (`.kjkmod`). See "The mods of a server" below. |
| `profile` | none | A profile whose mods the server has, instead of the list `mods`. |
| `records` | none | A list of record files that change the star systems, the vehicles, the factions and the animations. A server with `mods` or a `profile` cannot have it. |
| `save_every_s` | 30 | A universe is saved at least once in so many seconds, from 1 to 3,600. |
| `recordings` | 0 | How many recordings of each universe are kept, from 0 to 10,000. Each one has a minute. With 0 the server records nothing. |

A server has 1 to 64 `[[universes]]` tables. Each one has these settings. The first one is the
universe 0.

| Setting | Usual value | What it does |
|---|---|---|
| `planet` | required | The record of a planet, a moon or a station with a port. New players begin in this port. The planet has to be in a star system of the same universe. The section about the world says which stations have a port. |
| `listen` | required | The address where the process waits for players, over UDP. |
| `systems` | none | The star systems of this universe. Two universes cannot name the same star system. A star system that no universe names belongs to the universe 0. |
| `address` | the same as `listen` | The address where players find the process from outside. It is required when `listen` has the address `0.0.0.0` or the port 0, because no player can connect to these. |

A setting with a wrong name is an error.

### Ships that the sensors have not found

A player can change the own game so that it shows more than it should. The server therefore does not
send these things to a player who can see a space stage:

- a ship that no sensors of the player's side have found, and the people in its seats
- the shots and the missiles of such a ship, and what other ships and the lists of the game say
  about it
- the goods of a ship that the sensors have not scanned, also when that ship is the target, is
  docked at the player's ship, or is on its tow cable
- the next free number for a new ship and the state of the dice in space. They would tell that
  somewhere a ship was made or a pilot did something. The player gets the same numbers all the time.

The setting `hide_unknown_ships` is on unless you write `hide_unknown_ships = false`. A co-op host of
the game does the same. The host switches it off with the line `"host.hide_unknown_ships": "false"`
in the own `settings.json`. A player who plays alone gets every ship. `kjk net host-space` has the
option `--all-ships`.

**Players of one side share their sensors.** The player is sent what the sensors of these ships have
found: the player's own ship, the ships of its squad, and every ship with somebody of a group to
which someone of the player's crew belongs. So a pilot, a gunner and a passenger of one ship see the
same ships, and so does a player in another ship of the squad. The list of contacts on the screen
still has only what the own ship found.

**Some ships are sent although no sensors have found them.** Otherwise a player would collide with
ships that are not on the screen, or would be hit by shots from nowhere:

- a ship that is so close that the player sees it without sensors. This is 200 times its radius. A
  courier is seen from about 2 km away.
- a ship that could be at the player's ship within 1.5 seconds
- a ship whose shot or missile is in sight. A shot is in sight when it is at most 1,000 m away, or
  when it could be so near within 1.5 seconds.
- a ship whose missile flies to the player's ship or to a ship of the player's side
- the ships of the player's side. Their goods are sent too.
- the ship to which the helm keeps a distance, when somebody ordered that
- a ship that somebody in the player's ship has as the target. When the type of the player's ship has no
  sensors, a player with guns can take every ship in front of the guns as the target. The rule
  `vehicles.guns.sight_m` says how far away that ship can be.
- a ship that is docked to the player's ship, that carries or tows it, or that touches it
- a ship that was sent for one of these reasons in the last 3 seconds

The sensors keep a list of 64 ships at most. When this list is full, the server does not know whether
the sensors have found a ship behind the farthest one in the list. The player is sent such a ship
only when it is in the reach of the sensors.

The same rule applies to every part of space that the server sends to the player. When two parts of
space come near each other, the server leaves out the unknown ships of the other part too. A player
without a ship in that part of space has no sensors there. This is the case for a player who waits
for a seat in a ship, who floats in space, or who stands in a port. Such a player is sent only the
ships that are close, and never their goods.

The server looks for hidden ships at regular intervals. When a new ship comes into a part of space
that a player sees, it looks again before it sends that ship.

A ship that is not sent is not on the screen either. A ship with a cloak disappears from the
screen, and a player without sensors sees only what is close. A ship with heavy goods still speeds
up more slowly, and everybody can see that.

Four things can still tell something about an unknown ship. A player sees that another ship is hit,
also when the shots are not sent. A person who floats in space outside of a ship is sent like every
other person. The names of the templates of all objects that were made in play are in the state of a
cell. The values that a mod keeps, and the messages of a mod, are sent as the mod wrote them.

The switch takes extra time for each player who may not see something, because that player needs a
list of the ships of its own. Players who know the same ships use one list together. The checks are the
groups `unknown ships` and `hosts of unknown ships` of `kjk sim probes`. The second one measures the
time of a host with 64 players and 300 ships, with the switch off and on.

## The mods of a server

A server loads the mods that `mods` or `profile` names. It has their records, their rules, their
WASM modules and their scripts, and the rules of the session from `[session]`. They work in the
ports, in space and in the areas of KOTOR.

- **The players need the same mods.** Each player needs a profile with the same mods in the same
  versions and in the same order. A player with other mods cannot join, and the game names the mods
  of the server. On a server without mods, the game leaves out the mods of the player's profile and
  joins without them.
- **Mods for pictures, sounds and screens.** A server does not need them, and nobody compares them.
  Leave them out of the server's list. Each player can have others.
- **The game.** All mods of a server have to be for the same game. With mods for KOTOR 2 the
  characters, the star systems and the areas are those of KOTOR 2, and the players need KOTOR 2.
- **Several areas.** The players of a server are in several areas at once. Each mod with code
  therefore needs `multi_cell = true` under `[streaming]` in its `mod.toml`.
- **A defeat.** A project whose rules say `defeat = "load_save"`, or nothing about it, has
  `"safe_place"` on a server, because no player can load a save there.

The game pauses a mod with a mistake and plays without it. A server does not start then. `kjk-server
check` and the start of the server name the mod and say what is wrong with it. These mods cannot be
on a server:

- a mod that is missing, whose `mod.toml` has a mistake, or whose code does not load
- a mod with code that works only while one area is active
- a mod that reads rows of the game's tables (`[wasm].rows`), when the settings name no `kotor1` and
  `kotor2`
- a mod that changes files of the game with the TSLPatcher
- a mod with maps of its own (`maps/`), or with solid objects of Jedi Academy in an area, when the
  server has the areas of KOTOR

A native crate is a part of the program and not a file that a program can load. So `kjk-server` cannot
load the native crates of a project. Such a project needs a server program of its own, and its
players need a game with the same crates. See "A program of your own".

## Joining with the game

A player joins the address of any universe, as in a game that another player hosts:

```sh
kjk join 203.0.113.5:7401
```

- The player needs KOTOR 1, because the characters look like those of KOTOR 1. On a server with
  mods for KOTOR 2 the player needs KOTOR 2 instead. On a server with the areas of KOTOR the player
  needs the same files of KOTOR 1 and KOTOR 2 as the server.
- The fights are those of KOTOR. The server does not know whether its players have Jedi
  Academy.
- The game has to be the same build as the server (`build`).
- The game has to have the same vehicles, parts and star systems as the server. Without mods it
  has them. When the server has files in `records`, the player needs a mod with the same
  records. A player whose records differ cannot join, and the game says why. It is simpler to put
  such records into a mod and to name it in `mods`.
- Nobody is the host. So nobody can cheat, turn a mod on or off while the game runs, or move the
  clock forward by resting. Nobody can make other players leave an area before they are ready
  either. A player who tries it is told so.
- A new player gets a seat and a new character in it. The character has the name of the player.
  On a server with the areas of KOTOR it also has one of the faces of KOTOR 1, and it can use the
  items and the classes of KOTOR 1. On a server without the files of a game a character has no face
  in the menus.
- The seat and the character stay the player's own after the player has left, and also after the
  server was stopped and started again. The player's game saves the number of its seat for each
  server. It also does this for a server to which the player flew. So the player joins any universe
  of the server again and plays the same character, in the ship or in the place where it was.
- A new player cannot join while every seat has a player or is kept for one. This changes when one
  of the players has been away for more than a minute. Then the seat of the player who has been away
  the longest opens, and the next new player gets it with the character in it. The players of a ship
  that arrives from another universe get such seats too, and they keep their own characters. The
  server writes this into its output. Choose `seats` large enough for all the players that you expect.
- A ship from another universe can also arrive while every seat is kept. Its players then get the
  seats of the players who have been away the longest, and for more than a minute. The characters
  that were in these seats are stored, and nobody can play them again. A universe keeps as many of
  them as it has seats, and removes the oldest ones.
- The game tells each player what became of an action, such as why a ship cannot jump now or why a
  door stays locked. The server sends only what happened, and the player's game puts it into words in
  its own language.
- Nobody can pause the game on `kjk-server`. A project with a server of its own can allow it with
  `pause = "anyone"`, which is also what counts when the project says nothing
  (`docs/modding-sdk/campaign.md`).

## When a process stops

- **A universe.** Start a second process with the same number. It waits as long as the first
  one runs. When the first one stops or crashes, the second one gets the universe after at
  most 5 seconds and goes on from the last save. The players connect again and have the same
  characters. What happened after the last save is lost. A trade, a docking and a ship that
  leaves for another universe are saved at once. The ship arrives there after this save, so
  a crash cannot bring it back or double the credits of its crew.
- **The directory.** The universes go on without it. No process can take over a universe until
  the directory has run again for 3 seconds. A new server also needs these 3 seconds to start.
- **Everything.** Start all processes again. A player who comes back gets the same character.

## Recordings

With `recordings = 60` a server keeps the last hour of each universe. The files are in the
folder `recordings/universe-0`, `recordings/universe-1` and so on, in the folder of the saves.
The name of a file is its first tick. A recording has the universe at its beginning and all
that the players did. A program that replays it gets the same universe again, tick for tick,
so a fault can be looked into without the players.

```sh
kjk-server replay 1 saves/recordings/universe-1/000000005417.kjkr server.toml
kjk-server replay-cell 1 0 saves/recordings/universe-1/000000005417.kjkr one-cell server.toml
```

`replay` plays a recording of the universe 1 again and says whether everything is the same. It
also lists the cells. `replay-cell` makes recordings of the cell 0 alone and writes them into
the folder `one-cell`. They replay without the other cells of the universe, and `replay`
reads them too.

`audit` lists every event of a recording, such as who died, who docked and what a mod changed.

```sh
kjk-server audit 1 saves/recordings/universe-1/000000005417.kjkr server.toml --actor "player 1"
```

It has the options of `kjk mod audit`, and `kjk-server audit --help` lists them.
`docs/modding-sdk/event-log.md` describes the options and the lines of the list.

A cell alone does not know what comes from another cell, such as a ship that arrives. The
recording of the cell ends at such a tick, and the next one begins right after it.
`replay-cell` names the ticks that no recording has. In the checks a cell needed others in
fewer than 1 of 1,000 ticks.

The recording of the last minute is lost when a process is killed. A recording can only be
replayed with the same version of `kjk-server` and the same settings.

## The world

The program has a small world of its own (`Ports`). It needs no files of a game. The star systems
are those of kjk and of KOTOR 1. Every planet and moon in them has a port. A station has a port when
its record has no `vehicle`. Ships dock at the other stations instead, and all stations of kjk and of
KOTOR 1 are of this kind. A port is a flat field with 16 landing places. A player can
walk, board a ship, fly into space, jump to another star system and land in any port. The ships
stand in the port where new players begin. The other ports only run while somebody is there or
flies down to them.

The planets and the moons of a generated galaxy have ports too, such as those of the frontier around
Halvane. Nobody knows these planets before a ship is near them, so their ports have no records of
their own. The record of the galaxy says that each of its planets and moons has one. All of these
ports have the same name with another number behind it, and the number is the place on the planet. So
the server and the game of each player make the same field at the same place. A ship that stands in
such a port is still there after the server has stopped and started again.

No player can load a save of a server. When no player of a group stands any more, all of them wake up
where the area begins, after the time in the rule `downed.waking.wait_ms`. Somebody aboard a ship
wakes up where they lie. A project can choose `defeat = "script"` in `[session]`, and then one of its
mods decides.

A port on a planet or a moon has day and night. The field `at_deg` in the record of a site is the
latitude and the longitude of the site. The ports have none in their records, so they are all on the
equator of their planet, at the longitude 0. The star comes up in the east, which is the X axis of the
port. It is highest at noon and goes down in the west. One day takes about as long as the planet needs
to turn around itself (`spin` in its record), and that is 24 hours on Taris. A planet without a `spin`
turns only against its star, once in each round.

- By day the air has the colour `air_color` of the planet, and it hides the stars. In the morning and
  in the evening the sky is red near the star. A planet without air has a black sky with stars by day
  too.
- The light of the star falls on the port by day. At night the lamp of the port shines with about
  half as much light as the star does by day.
- The other planets and the moons of the system are in the sky where they are at that time.

The game of each player works this out from the time of the galaxy, which the server tells. A server
does not send any light. The port of a station has the same lamp and the same stars at any time. The
areas of KOTOR keep the light that is baked into them.

`kjk play --stage port:dantooine@18` shows the port on Dantooine at 18 o'clock there, when the star goes down.
The name behind the colon is the last part of the ID of the planet or the whole ID. The star is highest
at 12 o'clock. The code is in `crates/game/src/port_sky.rs`, and the group `day and night at ports` of
`kjk sim probes` checks it.

The space stage of the game has the same ports (`docs/VEHICLES.md`, "Travel to other places").
The stage itself is an area of the waystation of Halvane, so ships can also land there. The
names of these ports begin with `land` instead of `port`.

The server sends only the name of a port, and the game makes the port by itself. The crate
`server_port` does this in both programs. The name has the planet in it and a number that is
made from all records of vehicles and star systems. So the game finds out from the name when
its records are not those of the server.

### The areas of KOTOR

When the settings name the folders of both games, a ship can also land in the areas of KOTOR 1
that have landing places, such as the Upper City of Taris or the courtyard of the Jedi Enclave
on Dantooine. A ship can also dock at Yavin Station, and its people then walk into the station. The
port of the Star Forge stays shut, because a server has no story that brings the Ebon Hawk there.
The server needs KOTOR 2 because kjk adds the Force powers of KOTOR 2 to KOTOR 1.
Nothing of the games is drawn, and no part of the program that draws is in `kjk-server`. A server
whose operator has no games works as before.

On a server with mods for KOTOR 2 these are the areas of KOTOR 2. What the mods add to an area
(`areas/`) is there too.

- The server loads an area when a ship flies down to it or docks at a port that leads into it. The
  ship waits above the area until then, and the universe goes on meanwhile. The area ends 10 seconds
  after everybody has left, and its state is saved with the universe.
- The people, the shops, the doors inside of the area and the scripts work as in the game.
- A door or a script that leads to another area of KOTOR 1 brings the player there, also when no ship
  can land in this area. The server loads the area first. The player stands still until the server and
  the player's game have loaded it, and everybody else plays on. The members of the player's group come
  along when they are in the same area. A project can write `new_module = "place"` into `[session]`
  ([`modding-sdk/campaign.md`](modding-sdk/campaign.md)). Then all players in the area come along. The
  value `everybody` means the same as `group` on a server, because its players do not know each other.
- A ship stays where it landed. A player who went on through a door has to walk back to it.
  The area goes on while somebody's character is inside of the ship, also when this player is not
  connected. So the ramp still leads outside when the player comes back.
- When an area does not load, or when the server does not have it, the player stays and is told so.
  The conversations and trades of the player and of the player's group end all the same.
- `kjk-server check server.toml` loads every area once in which ships can land, and says why one does
  not load.
- The files in the folder `Override` of KOTOR 1 count on the server. The game of a player loads
  the same area from the player's own files. When the two areas are different, the player's
  connection ends, and the game says why.
- A save with an area of KOTOR needs the folders again. Without them the universe does not start,
  and the program says why.
- The names of the ports begin with `game` on such a server. So a player's game knows that ships
  can land in the areas there.

### A program of your own

Most projects need no program, because `kjk-server` loads their mods. A project makes a small program
of its own out of the crate `kjk_server` when it has native crates, when Rust code approves its trades,
or when a part of it looks at the universe:

- `Ports::with_mods(settings, mods)` makes the world above with the mods of the project.
  `Mods::of(settings, engine)` reads the mods that the settings name. A project with native crates of
  its own puts them into `engine`
  ([`modding-sdk/native/README.md`](modding-sdk/native/README.md)). A program can also fill `Mods` by
  itself. It then has the hooks of the mods (`session::mod_hooks::opened`), their records, and the
  plugins of modules for vehicles and star systems. The records in the settings come after those of
  the mods. The mods also run in the areas of KOTOR, when the settings name the folders of the
  games.
- `sim::set_trade_approver` lets the program approve or refuse each trade of a mod
  ([`modding-sdk/campaign.md`](modding-sdk/campaign.md)). It counts for the whole process.
- `Ports::with_program` adds a part that looks at the universe after each tick and changes
  something in it. See "What your program can read and change".
- `run::directory` and `run::universe` do everything else. `run::all` runs them in one process.

The sample [`samples/projects/settlers`](../samples/projects/settlers/README.md) is such a
program. The games of the players need the same mods. When a program fills `Mods` by itself, the server
does not tell the players which mods it has. It compares only the rules and the records.

### What your program can read and change

`Ports::with_program(make)` adds a part of your own to the universe. `make` gets the number of the
universe and makes an object with the trait `Program`. The server calls its function `after` when
ticks have ended, up to 125 times in a second. The function runs between two ticks, on the thread
that talks to the players. It must not wait for a disk or a network. Let a thread of your own do
such work, as the journal of the sample does (`host/src/journal.rs`). A world of your own returns the
object from `World::program`.

The process makes the object before it has the universe, and another process can have the universe
until then. So the object must not write anything before the first call of `after`. When `make` returns
an error, for example because it cannot reach a database, the process ends with this error.

`after` gets the list of the ended ticks (`kjk_server::Landed`). Each tick has:

- `events`: everything that happened, in the right order, with the topics and the facts that mods
  get ([`modding-sdk/tier2-spec.md`](modding-sdk/tier2-spec.md)). No event is missing, so a program can
  write all of them into a database. An event names at most two characters or vehicles. Somebody else
  can have their short numbers later, so write down `DeferredModEvent::permanent_ids`.
- `stepped.step.snapshots`: every cell that ran, as it was after the tick. Reading them does not
  slow down the game.
- `input`: what the players and the program did.
- `tick` and `msec`: the number of the tick and how many milliseconds it took in the game.
- `frames`: where each cell that runs is in the universe after the tick.

After a crash the universe goes on from its last save, and the ticks since then come a second time.

The second argument (`Running`) can do this:

- `tick()` is the last tick that has begun. An order counts from a later one.
- `order(cell, order)` changes something in the world with the next tick. The orders wait while a
  player pauses the game. They are below.
- `set_interest(added)` changes what each player is sent (`sim::interest::AddedInterest`). `always`
  names characters and ships that a player is sent at the full rate at any distance, up to 16 in
  each cell that the player has. `hidden` names those that a player may not know of. They are not
  in the data for this player at all, so no changed game can show them. `windows` names more cells
  that a player is sent. `crafts` names a ship from which a player looks, when that is not the ship
  with the player's character. `by_sensors` does the same as the setting `hide_unknown_ships`,
  except that setting it to `false` does not turn off `hide_unknown_ships = true` from the settings
  file. What you set counts until the next call.
- `read(look)` lets a function look at the whole universe (`sim::Universe`), also at what no
  snapshot has. The game waits for it, and the next recording begins after it. Use the snapshots
  for everything that you read often.

The server calls `end` once when it stops, with the ticks that ended since the last `after`. There
can be none. The check is the approved test
`kjk_server_program_of_a_project_changes_its_universe`.

These are the orders (`sim::action::HostOrder`):

- `Craft` puts a ship or a vehicle into a cell, in a state that the program has, for example out of
  a database. The state has the damage, the shields, the fitted parts and the cargo. Its seats have
  to be free. `cell` in `order` names the cell. The event `vehicle.created` has the new number of
  the ship and the `key` of the order. The other orders find their cell by themselves.
- `Component` writes or removes the row that somebody has in a component of a mod.
- `Seat` puts a character into a seat of a ship in the same cell. With `InternId::NONE` as the seat
  the character gets the first free one.
- `KeepActive` keeps the cell of open space around a ship running when no player is near. A stored
  cell comes back for it. The order counts until another one with `keeps` off, and a save has it.
  A cell that runs takes time in every tick, and it uses one of the places for active cells.
  `World::cells` decides the same for the areas.

A recording has these orders, so a replay needs no database. No player can send them. When an order
cannot be carried out, the event `change.refused` has the reason, and its `mod` is `Host`. The
checks are `the program of a server changes the world` of the group `components of mods` of `kjk sim
probes`, and `the host keeps a cell without players` of its group `space cells`. The approved test
`kjk_server_program_of_a_project_changes_its_universe` runs a whole server with such a program.

A project with another world implements the trait `World` and passes it to `run::universe`.
`World::begin` makes a new universe. `World::level_of` finds the levels of a saved one, and the
process ends with its error when it cannot. `World::cells` says which cells run, and where a new
player begins. The other two functions can be left out. `World::settle` tells a universe what its save
does not have, because it comes from the settings, such as `traffic`. `World::program` makes the
part of your own that the section above describes.

## Limits

- The whole game has been tried only on servers without mods. The checks of a server with mods join
  with the network client of the game, and they do not draw anything.
- The areas of one game are in the world, never those of both. Without mods they are those of KOTOR 1.
  They are there only when the server has the files of both games.
- The program loads no native crates of a project and no maps of a mod. See "The mods of a server".
- A mod for KOTOR 2 has the star systems of KOTOR 2. Its server has none of those that only KOTOR 1
  has.
- A ship has a room inside only when its record describes one. Of the vehicles of kjk these are the
  courier, the freighter, the frigate and the waystation.
- On a server with mods, the groups of players (`set_group` in
  [`modding-sdk/factions.md`](modding-sdk/factions.md)) are plain numbers, and each universe has
  its own groups. A character keeps its number on the way to another universe. When a mod there
  uses the same number for other players, the newcomer is in their group and counts as their
  friend. The newcomer then also shares the credits, the items and the experience of that group, when
  these belong to groups ([`modding-sdk/campaign.md`](modding-sdk/campaign.md), "Things of a
  group"). A mod can prevent this in two ways. It can use numbers that no other universe uses, for
  example with a range of numbers for each universe. It can also set the group again, for example
  with a system that looks at the players in regular intervals.
- A ship with an area of the game inside, such as the Ebon Hawk, takes the area along to the other
  universe. It stays when the process there does not have the area, for example because it has other
  mods. It also stays when another ship has the same area there, because each universe has an area only
  once. The players on board read why.
- The variables that all scripts of the game share, and the journal, belong to a universe. They do not
  go along with a ship. The scripts in the area of a ship use those of the new universe after a jump.
- A ship cannot change the universe while somebody aboard fights, trades, talks or plays pazaak. After
  30 seconds (`cells.leave_wait_ms` in `data/rules/space.toml`) its journey ends, so one player
  cannot keep the others in a jump for ever. The pilot can start again.
- The messages between the processes have a checksum but are not encrypted. Do not put the
  address of the directory on the public internet.

## Checks

`cargo test -p approved_tests --test m4_regressions kjk_server` runs two universes and three
players in one process. The players connect over UDP. Two of them fly a ship to the other
universe. Then the server stops and starts again. In another check a player with the network
client of the game lands on a planet, flies to the other universe and lands there. It also lands
in an area of the game, which the check makes up because it has no game files. There it walks through
a door into another area and back to its ship. It also tries a door to an area that is missing, and it
is told so.

The example `checks` runs the same checks and more of them, without files of a game:

```sh
cargo run --release -p kjk_server --features probes --example checks
```

The names of checks can follow after `--`. Without a name all of them run.

| Check | What happens |
|---|---|
| `crew` | Two players fly a ship to the other universe, and the server stops and starts again. |
| `game` | A player with the network client of the game lands on a planet and in an area of the game, and flies to the other universe. A player with other records is refused. |
| `areas` | A player stands in the area inside of the Ebon Hawk while the ship flies to the other universe. The check makes up the area, because it has no game files. |
| `mods` | A server has three mods with records, rules, a WASM module, a script and a `[session]`. A player with the same mods plays in a port and in an area of the game. Players without mods or with another version of one are refused and read which mods the server has. Eleven wrong lists of mods are named. |
| `friends` | The sample project Wayfarers runs on one server without a window. One friend finds a wreck and lands on the moon, while the other one is on the planet. The server stops and starts again, and both go on. |
| `generated` | A player jumps from Halvane to a star system that a generator made, and lands on a planet there. The server stops and starts again, and the player's ship is still in the port. |

`kjk sim probes --only "areas of a server"` needs the files of both games. It loads every area of
KOTOR 1 as the server does, and compares it with the area in the game.

### A trial with the whole game

`kjk server-trial` plays the game on a running server. It needs the files of both games and a build
of the game with the feature `probes`:

```sh
cargo build --release -p kjk_server
cargo kjk-probes
kjk server-trial
```

The command starts `kjk-server` as a directory and as two universes, each in a process of its own.
Then it starts the game twice with `kjk join`, for the players Anna and Ben. Both games draw
everything, but they open no window. The players use the keys of the game. They do the following:

1. They arrive in the port, walk to a courier each and fly up. Anna flies to Ben's ship.
2. The server stops and starts again. Both players join again and land on Dantooine. They walk out
   of their ships and meet.
3. They walk back into their ships and fly up. Anna jumps to Tatooine, which is in the universe of
   the other process, and lands in the docking bay. Ben flies to a waystation.
4. Anna talks to the officer in the docking bay and walks through the door to Anchorhead. Ben shoots
   at the waystation, docks at it and walks in.
5. The server stops and starts again. Both players join again, and Anna goes back through the door
   to the docking bay. She walks into her ship over the ramp and sits down at the helm.

Both players leave after each step and join again in the next one. The command then compares the name,
the face, the seat and the place of each player with those from before. It also compares the places,
the directions and the hulls of the ships that the player saw. It does the same after the server has
started again. In the first two steps it also compares what the two games show of each other. In
the third step it checks that both games have a model for every ship.

The command prints a line for each check and fails when one of them fails. The pictures, the messages
of the games and those of the server are in `kjk-artifacts/server-trial`. Look at the pictures too,
because the command does not see what is wrong in them. `--server` names another program than the
`kjk-server` beside the game, and `--size` sets the size of the pictures.

Before each stage the command keeps the saves of the server and of the players in
`kjk-artifacts/server-trial/before`. When a stage fails, you can start again with this stage and do not
have to wait for those before it. `kjk server-trial --from travel` begins with the third stage. The
stages are `arrive`, `land`, `travel`, `visit`, `dock`, `come-back` and `board`. A trial without
`--from` deletes what was kept.

### Many players and killed processes

The example `proof` starts a process for each part of the server, and it needs no files of the games:

```sh
cargo build --release -p kjk_server
cargo run --release -p kjk_server --features probes --example proof
```

It has 64 players in two star systems. Another number of players can follow after `--`. A ship with
two of them flies to the other universe and
lands there. Then the process of that universe is killed, and a second process that waited
takes over. The directory is killed and started again. At last all processes stop, and all of their
recordings are replayed. On a computer with 4 cores that
ran the server and all 64 players, every player got at least 122 ticks in a second out of 125,
and at most 15 KiB in a second. The players of the killed process could play again after 5.6
seconds. The whole proof takes about a minute.

The example `endurance` looks for ships, players and credits that get lost or doubled when
processes are killed. It takes the time in seconds, the number of players and a number from which
all random choices follow. Without them it runs for 60 seconds with 12 players and the number 1.

```sh
cargo run --release -p kjk_server --features probes --example endurance -- 3600 12 1
```

It runs two universes with two processes each, and a directory. Two thirds of the players fly
between the two universes in crews of two, and the others walk. In flight the second player of
each crew stands up and walks about in the room inside of the ship. All players pay each other
credits the whole time. Credits for a character in the other universe wait there until the
character comes, so nobody pays a player in the other universe who never travels.

In each round the check kills and restarts processes for 15 to 45 seconds. Many of the kills
happen right after a ship has left or arrived, because this is the moment in which the most can
go wrong. After that every player has to get back to the own character within 90 seconds. Then
everything is stopped, and the check reads the saves as a starting server does. Each ship and
each character has to be there exactly once, and the sum of all credits has to be the same as at
the start. When something is wrong, the check says so and keeps the saves and the messages of
all processes in a folder of `/tmp`.

The longest run so far took 2 hours and 11 minutes, with 12 players, 8 ships and 120,000 credits
on an x86-64 computer with 4 cores. It had 236 rounds, and no ship, character or credit was lost
or doubled. A run of several days has not been done yet.

The word `steady` in front of the numbers changes what the example does. Nothing is killed then,
and the server runs for the whole time:

```sh
cargo run --release -p kjk_server --features probes --example endurance -- steady 604800 12 1
```

The check reads the memory of the server's processes every 10 seconds. It replays the recordings of
the server while the server goes on. At the end all ships, characters and credits have to be there,
every recording has to have the same end as the server had, and the memory may not grow. From a run
of an hour on, the middle value of the last quarter may be at most 5% and 16 MiB above that of the
second quarter. This run has not been done yet.

A server forgets what nobody can ask for any more. Every ten seconds each active cell forgets the
characters who died in it and whose bodies are gone. The items go too that nobody could take from
them. The cell also forgets the times of old hits, and it keeps the newest 1,000 lines of each list of
what its scripts reported. The host forgets what a cell is when the cell is not active and no player
needs it.

## ARM Linux

`kjk-server` and the example `proof` also run on Linux for 64-bit ARM (`aarch64-unknown-linux-gnu`).
This was checked on a computer with an x86-64 processor, which emulated the ARM processor with
QEMU. The proof passed with 4 players. The emulator does not show how fast a real ARM server is.
It also does not show errors between threads that only a real ARM processor can have, because
such a processor can write to its memory in another order. A real ARM server has not been tried
yet.
