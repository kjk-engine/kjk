# Wayfarers

Each player has a character, a purse and a ship. The players look for places, land on planets and go
aboard wrecks. This project shows that the same content works in three kinds of games.

The mod in this folder has the stars, the ships and the script. It has no `[session]`. Each of the
folders in `rules/` is a very small mod that has only the rules of a session:

| Mod | Kind of game |
|---|---|
| `rules/alone` | One player. The credits belong to the group, and a defeat loads the last save. |
| `rules/together` | Up to six players in one game. Credits, items and experience belong to the character of each player. |
| `rules/server` | Up to 32 players on a server without a window that runs all the time. Nobody can pause it. |

A profile has the content and one of the three:

```toml
[[layers]]
name = "wayfarers"
kind = "mod_folder"
path = "samples/projects/wayfarers"

[[layers]]
name = "rules"
kind = "mod_folder"
path = "samples/projects/wayfarers/rules/together"
```

- **The star system Lantern** has a planet with a landing place, a moon, a station and three places
  to find. The landing place is an ordinary module. It has room for three ships.
- **The own ship.** Shift+G opens a screen with a button that calls the ship. Each character gets one
  ship. It comes down on the ground 16 metres in front of the character. When something is in the way
  there, it tries four other places, and the screen says where it is. The mod writes down the
  permanent number of the ship in a table, so the ship stays theirs after a save.
- **Places to find.** The first character who flies to a place gets 200, 300 or 500 credits.
  At the Drifting Cargo there are four cargo capsules close to each other. The flight ends about 4
  kilometres away from them, and the pilot flies the rest of the way without the fast flight.
- **Wrecks.** A pilot who docks at a ship that is out of action gets 600 credits, once for each
  wreck. A player can walk into the wreck through the port. The Silent Freighter is a barge from
  `records/ships.rec.toml`. Its port is at the end of a 6 m long tube at the nose, so the wings of
  the other ship do not touch the barge.
- **Raiders.** A pilot who puts a ship of the raiders out of action gets 250 credits. Two of them
  wait at the Raider Camp, and new ones come after 24 hours.
- **Parts.** The boarding gun shoots at parts and shields and spares the hull. The first ship still
  has free mounts for a missile launcher, a booster and one more small device.

The script never asks which kind of game it is. It names the character who earned something, and the
rules of the session say whose purse that is.

## A server for a group of friends

The file `server.toml` has the settings of a server with `rules/server`. This command starts it, and
the players join the address of the computer at the port 9301:

```sh
kjk-server run samples/projects/wayfarers/server.toml
```

Change `secret` before other computers can reach the server. The profile of each player needs the mods
`samples/projects/wayfarers` and `samples/projects/wayfarers/rules/server`, in this order. The server
needs no files of a game. The players then land in a port on Wick, which is a flat field with ships.
With the folders of both games in `kotor1` and `kotor2` a ship can also land on the plains of Khoonda.
[`docs/SERVER.md`](../../../docs/SERVER.md) describes the settings and the saves.

## What the check does

`cargo run --release -p vehicle_probes --features mods --example projects -- wayfarers`

One player finds all three places, and the group has 1,000 credits afterwards. Then six players call
their ships and fly to six different places at the same time. One of these is in another star
system. The first three players have 300, 500 and 200 credits afterwards, and the other three have
none. The same happens in a universe of a server, whose players come after it has begun. In the last
part a ship docks at a wreck and gets 600 credits once.

`cargo run --release -p kjk_server --features probes --example checks -- friends` runs the server with
the settings of `server.toml`. Two players connect to it over UDP.
