# Gate Lanes

Four sectors are joined by gates. Factories, traders, patrols and raiders live there, also when no
player is near. This project shows a world that works without the player.

- **Sectors and gates.** Each sector is a small star system (`records/sectors.rec.toml`). A ship can
  jump only within 20 kilometres of a gate, and it comes out of the gate at the other end. The travel
  rule `lanes_only = 1` and lanes of the kind `gate` do this.

  | Gate | Joins |
  |---|---|
  | Ore Belt to Foundry | the mine and the smelter |
  | Foundry to Sunfield | the smelter and the solar works |
  | Foundry to Harbour | the smelter and the free port |
  | Sunfield to Harbour | the solar works and the free port |

- **Factories.** Each of the four factories makes one good and uses up others
  (`records/goods.rec.toml`). The mine makes ore and needs energy and food, for example. A factory
  runs out of what it needs when no trader comes.
- **Traders.** 60 freighters carry the goods. Three carriers patrol between the gates, and five
  groups of raiders wait at gates.
- **Carriers.** A carrier has turrets on both sides and on the top. Members of its crew without a
  body fire them. A player or a companion can take each seat. When somebody attacks a carrier, it
  launches four fighters that attack this ship. It can do so again after 10 minutes.

The simulation of the trade is a part of kjk. Only the fighters need a script
(`scripts/gatelanes.rhai`).

## What the check does

`cargo run --release -p vehicle_probes --features mods --example projects -- "gate lanes"`

A ship at the mine wants to jump, and the jump is refused because no gate is near. The ship flies to
the gate, jumps, and comes out at the gate of Foundry. In the second part 48 hours pass without a
player. Traders have then brought something for each of the nine needs of the factories, and no
factory has run out of what it needs. The 48 hours pass once more in one step, as after a break of
the game, and again no factory has run out. In the third part a player shoots at a carrier. It
launches four fighters once, and all of them attack that player.
