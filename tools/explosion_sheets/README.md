# Explosion sheets

These scripts make the fire, smoke, dust and gas of the Enhanced explosions. The game reads the results from `crates/game_effects/textures`, and `crates/game_effects/src/explosion_sheets.rs` unpacks them.

`simulate.py` solves the motion of the air on a grid on the graphics card. Fuel burns where it meets air. The burning gas expands, heats up, cools by radiation and leaves soot. The script then renders 64 frames of each effect. All of the pictures are made by these scripts, so no outside footage is used.

| Sheet | What it shows | Width | Length |
|---|---|---|---|
| `fireball` | A fuel-rich charge that explodes at floor height | 7.8 m | 1.4 s |
| `burst` | Dust and thin powder smoke thrown sideways | 8 m | 1 s |
| `puff` | One slow roll of gas or cold vapour, as a loop | 3.9 m | 3.2 s |
| `flame` | Fuel burning on a floor, as a loop. No effect uses it now, so `pack.py` skips it | 1.8 m | 1.6 s |

## How to make them again

The scripts need an NVIDIA graphics card and Python with `warp-lang`, `numpy` and `pillow`. On the owner's PC, start them through the job queue.

    python simulate.py fireball,burst,puff out --n 256
    python contact.py out/fireball.npz fireball.png
    python pack.py out ../../crates/game_effects/textures

`contact.py` draws the frames over a dark room, so a simulation can be judged before the game has it. A smaller `--n`, such as 128, is a quick trial.

A build of the game with the feature `disk-shaders` reads the pictures when it starts. Other builds contain them, so they must be built again.
