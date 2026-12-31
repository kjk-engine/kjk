# Settlers

A world for many players that runs all the time on a server without a window. This project shows how
a project makes a server program of its own, and how that program approves the trades of the players.

| Folder or file | What it is |
|---|---|
| `mod/` | The mod that the server and the games of the players have. |
| `server.toml` | The settings of the server. [`docs/SERVER.md`](../../../docs/SERVER.md) describes them. |
| `host/` | The program `settlers-server` in Rust. |

This project needs its own server program, `settlers-server`. In a game that starts without it, the
stars, the speeder and the bantha work, but no trade does. Nobody then gets the first 1,000 credits,
an engine or the thanks of the town. The datapad shows after 10 seconds that no answer came. The
section "The program" says how to start the server.

- **Two universes.** The star systems Farhold and Brine each have a process of their own. When one
  of them stops, the players in the other one play on.
- **The ferry** has ten seats and a room inside. It jumps from one star system to the other, and all
  who are aboard come along.
- **The datapad** opens with Shift+P. It shows the credits and has buttons for the speeder, an engine
  and the tax of the town, which is 50 credits. A settler gets 1,000 credits when they open it for
  the first time. The town knows this settler from then on, which is one point of fame. The fame
  travels along to the other universe, so nobody gets the credits a second time there.
- **The speeder** comes when its settler calls it, and it goes away again with another button. Nobody
  can send it away while somebody sits in it. An item can call it too (see "The remote control").
  There is also a bantha, which is an animal that
  settlers can ride.
- **The tuned engine** costs 600 credits. Its values are rolled when it is made, so no two of them
  are the same. When the ship is gone before the engine is in its place, the settler who paid gets
  the 600 credits back.

## The remote control

A settler who uses the item `settlers_remote` calls the speeder, as with the button of the datapad.
`mod/mod.toml` names the item in the list `items`, and the function `on_item_use` of the script does
the work.

The item itself is not in this folder, because its file has a format of the games. Make it in kjk
Studio. Open the window **Items & quests**, copy an item that casts a spell on its user, and save the
copy as `settlers_remote.uti` in the folder `override` of the mod. The spell needs a script
(`ImpactScript` in `spells.2da`), because the game tells a mod only about items that run a script.
[`tier2-spec.md`](../../../docs/modding-sdk/tier2-spec.md) has a shorter example of such an item.

## The program

`host/src/lib.rs` starts the server of kjk with the mod of the project. `host/src/ledger.rs` is the
approver of the trades. It writes each trade into a file, the ledger, before the game does it. A
project with a real database would ask it there. The script gives nothing away before the answer has
come.

`host/src/journal.rs` hears of every tick. It writes everything that happens in a universe into the
file `saves/journals/journal-<number>.txt`. Each line has the tick, the cell, the name of the event,
the permanent numbers of the characters and vehicles, and the facts of the event. So somebody who
runs the server can look up who did what. The line `started` stands before the first event after each
start of the server.

```sh
cargo build --release -p settlers_host
settlers-server check samples/projects/settlers/server.toml samples/projects/settlers/mod
settlers-server directory samples/projects/settlers/server.toml
settlers-server universe 0 samples/projects/settlers/server.toml samples/projects/settlers/mod
settlers-server universe 1 samples/projects/settlers/server.toml samples/projects/settlers/mod
settlers-server ledger samples/projects/settlers/server.toml
```

The commands with `directory` and `universe` run until Ctrl+C. The last one prints what everybody has
got and given. Change `secret` in `server.toml` before other computers can reach the server.

A trade that took longer than `trade_approval_s` is refused in the game, and it can still be in the
ledger. A real project has to compare the two after a failure.

## What the check does

```sh
cargo build --release -p settlers_host --features checks
cargo run --release -p settlers_host --features checks --example settle
```

It starts the directory and both universes, and three players connect. Everybody gets the first
credits and pays the tax. Two of them fly the ferry to the other universe, where the pilot buys an
engine and has too few credits for a second one. The third one calls a speeder and sits down in it.
Then all processes are killed, and the ledgers and the journals get half a line at their end, as
after a crash in the middle of a write. The processes start again. Everybody comes back, and the pilot pays the tax a
second time. At the end the ledgers have eight trades with the right credits, and the journals have
the same trades with the right characters. On Linux and macOS all
recordings then give the same result again. On Windows the check kills the servers at the end, so
they cannot write their last recording and nothing is replayed.
