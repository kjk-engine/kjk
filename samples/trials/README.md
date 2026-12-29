# Trials of the samples for vehicles and ships

These trials play five mods in the real game without a window and take pictures. Each trial has a
profile (`<name>.toml`) and a list of console commands (`<name>.txt`). They need KOTOR 2 and a
graphics card, so CI does not run them. A person looks at the pictures and compares them with the
tables on this page.

Run everything from the root of the repository. `kjk` is the program of this checkout
(`cargo build --release -p launcher --features probes`).

First build the modules of the samples, and make the mod for the shuttle from the template `ship`:

```sh
for name in customs podracer cloak; do kjk mod build samples/mods/$name; done
for name in customs podracer cloak salvage; do kjk mod check samples/mods/$name; done
kjk mod new samples/trials/my-ship --template ship --game tsl --no-add --no-git
kjk mod check samples/trials/my-ship
```

Each of these commands has to end with the exit code 0. Then run the trials:

```sh
kjk --profile samples/trials/customs.toml play --stage space --mute --headless --cmds "$(cat samples/trials/customs.txt)"
kjk --profile samples/trials/podracer.toml play --stage 605dan --mute --headless --cmds "$(cat samples/trials/podracer.txt)"
kjk --profile samples/trials/cloak.toml play --stage space --mute --headless --cmds "$(cat samples/trials/cloak.txt)"
kjk --profile samples/trials/salvage.toml play --stage space --mute --headless --cmds "$(cat samples/trials/salvage.txt)"
kjk --profile samples/trials/shuttle.toml play --stage space --mute --headless --cmds "$(cat samples/trials/shuttle.txt)"
```

In PowerShell write `(Get-Content -Raw samples/trials/customs.txt)` in place of
`"$(cat samples/trials/customs.txt)"`.

A run ends with the exit code 0 when all of its commands worked. Its pictures and dumps are in the
folder `kjk-artifacts/runs/<time>-<number>`. Look at `log.txt` in this folder too. No line may
say that a mod was switched off or that a function of a mod failed. A dump (`<picture>.json`) has
the numbers of the ships under `vehicles`. `systems` there is the player's own ship, and `crafts` has
all ships and objects in sight.

## Customs Patrol (`customs`)

The run takes about four minutes. It flies from Halvane to Corsin with three smuggled goods on board.

| Picture | What it has to show |
|---|---|
| `1-on-the-pad` | The character sits in the courier beside the landing pad. The right side of the screen has the list of the mod with the nearest ships and their distances. |
| `2-away-from-halvane` | Open space with the star and stars around it. The list on the right has no ship of the patrol. |
| `3-in-hyperspace` | Streaks of light. |
| `4-in-corsin` | Another star than before, which is red and orange. In the dump `seated.travel` is `null`. |
| `5-at-the-checkpoint` | The brown planet Varn. The list on the right has one or two ships called "Customs cutter" or "Unknown ship" with their distances. |
| `6-flies-on` to `9-flies-on` | On at least one of these pictures the upper middle of the screen says "Customs patrol: stop your ship". The line under it says "The fine is 750 credits. You have 18 seconds." or a smaller number of seconds. |
| `10-has-stopped` | The warning is gone. The player reads that 750 credits were lost. |
| `11-inventory` | The three smuggled goods are not there any more. The party has 1,250 credits, when the character of the stage begins with none. |

Pirates pull about one of four ships out of hyperspace on this way. Picture 4 then shows two hostile
couriers and no star close by. In this case run the trial again.

## Podracer (`podracer`)

The racer drives on the plains beside the old Jedi Enclave. The character first walks away from a
rock, so that there is room for the racer.

| Picture | What it has to show |
|---|---|
| `1-beside-the-racer` | The racer beside the character. It has no model, so it is three boxes: two long engines in front and a cockpit behind them. It floats 1.4 m over the ground. |
| `2-in-the-racer` | The camera is low behind the racer. The character sits in the open cockpit, and only the upper body is above it. |
| `3-speeds-up` | The racer is some metres further ahead. |
| `4-turns-left` | The racer leans to the left and points to the left of where it moves. In the dump its speed is more than 5 m/s. |
| `5-boosts` | In the dump the speed is higher than in the dump before, unless a wall or a rock stopped the racer. |
| `6-has-braked` | The racer stands still or almost still. In the dump its speed is under 5 m/s. |

## Stealth Field (`cloak`)

| Picture | What it has to show |
|---|---|
| `1-in-space` | The courier in open space. The lines at the bottom of the screen have the special part with its key G. In the dump all four numbers under `systems.shields` are more than 0. |
| `2-field-is-up` | The shields on the display are empty. In the dump all four numbers under `systems.shields` are 0. |
| `3-field-is-still-up` | The same. |
| `4-field-is-down` | The shields charge again, and the special part is not ready. In the dump at least one of the numbers under `systems.shields` is more than 0. |
| `5-field-is-ready-again` | The special part is ready, and the shields are full or almost full. |

## Salvage (`salvage`)

| Picture | What it has to show |
|---|---|
| `1-container` | A container with the model of the game drifts in front of the courier. The screen says "Take the cargo on board" with the key R. |
| `2-container-is-gone` | The container is gone. The player reads that the party got between 150 and 349 credits. |
| `3-rock` | A large rock out of three boxes in front of the courier. |
| `4-mine` and `5-mine-has-exploded` | The mine is there on the first picture, or its explosion. It is gone on the second one. In the dump the hull of the courier is 400 points lower than in the dump `2-container-is-gone`. |
| `6-wreck-field` | The planet Halvane Prime. Marks on the screen or the list of contacts show the objects of the wreck field, which are up to a few kilometres away. In the dump `crafts` has some of them. |
| `7-among-the-wrecks` | The courier is closer to the objects than before. In the dump more of them are near the courier, or their distance is smaller. |

## The shuttle of the template `ship` (`shuttle`)

| Picture | What it has to show |
|---|---|
| `1-beside-the-shuttle` | A grey box, which is 10 m long, 6 m wide and 4 m high, stands beside the character on the landing field. |
| `2-in-the-shuttle` | The camera is behind the shuttle. In the dump `seated.seat` is 0. |
| `3-in-space` | The shuttle in open space beside the waystation. |
| `4-in-the-room` | The character stands in the room of the shuttle. The room has grey walls, two brown seats and blue boxes for the reactor and the shield generator. Space is behind the windows. In the dump `seated` is `null`. |
| `5-the-other-way` | The other side of the same room. |
| `6-has-walked` | The character stands at another place in the room and is not in a wall. |
| `7-in-the-seat-again` | The camera is behind the shuttle again. |
| `8-the-small-ship` | The second ship of the template in front of the shuttle. It is drawn as boxes, and its booster is the engine of a swoop bike. |

Delete the folder `samples/trials/my-ship` when you do not need it any more. Git ignores it.
