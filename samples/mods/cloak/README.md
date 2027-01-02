# Stealth Field (`samples/mods/cloak`)

This mod adds a part that hides a ship from the sensors of others. What the part does is written
in Rust and runs as a WASM module.

- The key for special parts turns the field on for 20 seconds. After that the part has to rest
  for 25 seconds.
- While the field is up, other ships find this ship only from 5% of the usual distance. A courier
  finds another courier from 8,000 m, and a hidden one from 400 m.
- The ship has no shields while the field is up. They charge again when the field is down.
- A hit makes the field flicker for 3 seconds. During that time others find the ship from 60% of
  the usual distance.
- When the part breaks or gets too little power, the ship is visible again within half a second.

The mod shows how a part function works. `[vehicle.parts.stealth]` in `mod.toml` names the
function and says how often a part has its turn. The record `cloak:part/stealth_field` uses it
with `hook = "cloak:stealth"`. Its section `active` says which key begins the effect, how long the
effect lasts, how long the part rests afterwards, and how much power and heat it needs. The module
has the function `kjk_part_tick`. The game calls it with all parts whose turn it is. It changes the
numbers of their ships with `vehicle::change_stat`. The guide is in `docs/modding-sdk/tier3-spec.md`.

Build the module with `kjk mod build samples/mods/cloak`, and add the folder to a profile. In the
space stage the console command `vehicle cloak:loadout/courier_shadow` puts a courier with the
field next to the player.
