# Podracer (`samples/mods/podracer`)

This mod adds a vehicle that drives in its own way. The way it drives is written in Rust and
runs as a WASM module.

- The racer has two engines in front of the cockpit. Each engine has its own power and needs 0.6
  seconds to get to full power.
- The racer turns because the engine on the outer side of the turn pushes harder than the other
  one. It leans into the turn and slides outwards.
- With the boost key held, the racer goes 215 m/s instead of 160 m/s, and the engines get hot.
  The outer engine gets hot faster in a turn. After about 9 seconds an engine is too hot and goes
  out. The racer then pulls to the side of that engine until the engine has cooled down to half of
  its heat.
- The brake key brings out the air brakes.

The mod shows how a handling model works. `[vehicle.handling.twin_engine]` in `mod.toml` names
the model and its numbers. The record `podracer:handling/twin_engine_hover` uses the model and
sets the numbers. The module has one function, `kjk_handling`, which says how the vehicle speeds
up and turns in each tick. kjk adds the gravity, moves the vehicle and stops it at walls. The
guide is in `docs/modding-sdk/tier3-spec.md`.

Build the module with `kjk mod build samples/mods/podracer`, and add the folder to a profile.
`kjk mod drive samples/mods/podracer` drives the racer on a test ground without the game. In the
game the console command `vehicle racer` puts one next to the player.
