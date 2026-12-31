# Trials of the samples for vehicles and ships

These trials play six mods in the real game without a window and take pictures. Each trial has a
profile (`<name>.toml`) and a list of console commands (`<name>.txt`). They need KOTOR 2 and a
graphics card, so CI does not run them. A person looks at the pictures and compares them with the
tables on this page.

Run everything from the root of the repository. `kjk` is the program of this checkout
(`cargo build --release -p launcher --features probes`).

First build the modules of the samples, and make the mod for the shuttle from the template `ship`:

```sh
for name in customs podracer cloak; do kjk mod build samples/mods/$name; done
for name in customs podracer cloak salvage free-flight-tsl; do kjk mod check samples/mods/$name; done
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
kjk --profile samples/trials/free-flight.toml play --stage 003ebo --mute --headless --cmds "$(cat samples/trials/free-flight.txt)"
```

In PowerShell write `(Get-Content -Raw samples/trials/customs.txt)` in place of
`"$(cat samples/trials/customs.txt)"`.

The command `await` waits until a number of the game has a value, for example until the shields are
empty. If this does not happen in the given time, the run stops with the exit code 1, and `kjk.log`
has an error of `console` with the number. In the second line of each trial, `await` waits until
the loading screen is gone.

A run ends with the exit code 0 when all of its commands ran. This does not say that every command
did what it should. When the console refuses a command, `kjk.log` has a warning of `console` with
the reason. The file `kjk.log`, the pictures and the dumps of a run are in the folder
`kjk-artifacts/runs/<time>-<number>`. No line of the file may say that a mod was switched off or that
a function of a mod failed. A dump (`<picture>.json`) has the numbers of the ships under `vehicles`.
`systems` there is the player's own ship, and `crafts` has all ships and objects in sight. The
credits and the items of the party are under `loot`.

## Customs Patrol (`customs`)

The run takes four to six minutes. It flies from Halvane to Corsin with three smuggled goods on board.

| Picture | What it has to show |
|---|---|
| `1-on-the-pad` | The character sits in the courier beside the landing pad. The right side of the screen has the list of the mod with the nearest ships and their distances. |
| `2-away-from-halvane` | Open space with the star and stars around it. The list on the right has no ship of the patrol. |
| `3-in-hyperspace` | Streaks of light. |
| `4-in-corsin` | The brown planet Varn, which is close in front of the courier and fills the picture. In the dump `seated.travel` is `null`. |
| `5-at-the-checkpoint` | The planet Varn at the right side of the picture. The checkpoint is 15 km in front of the courier. The patrol is not in sight yet, because its ships appear at a distance of 9 km. |
| `6-the-patrol-is-there` | Two ships of the patrol are in `crafts` in the dump. They are more than 8 km away, which is out of the reach of the scanner. The list on the right can therefore be empty. |
| `7-the-patrol-comes` | The list on the right has one or two ships with their distances. The ships of the patrol are couriers, so the list calls them "Courier". A ship that the sensors have not identified yet is called "Unknown ship". |
| `8-has-to-stop` | The upper middle of the screen says "Customs patrol: stop your ship". The line under it says "The fine is 750 credits. You have 18 seconds." The number of seconds can be a little different. No dump has these words, so look at the picture. In the dump the courier still flies, and `loot.gold` is 2000. |
| `9-has-stopped` | The warning is gone. In the dump `loot.gold` is 1250, and `contra_codes` is not in `loot.party` any more. |
| `10-inventory` | The three smuggled goods are not there any more. The party has 1,250 credits, when the character of the stage begins with none. |

Pirates pull about one of four ships out of hyperspace on this way. The dump `4-in-corsin` then has
two more ships, and no star or planet is close by. The run stops at this place with the exit code 1,
and the error in `kjk.log` has `await /vehicles/crafts/1/id == null`. In this case run the trial again.

## Podracer (`podracer`)

The racer drives on the plains beside the old Jedi Enclave. The character first walks away from a
rock, so that there is room for the racer.

The combat mode of KOTOR pauses the game when an enemy comes into sight, and kinraths live on these
plains. After this pause the game does not pause by itself again while the party sees an enemy, and
for 10 seconds after that. The trial therefore calls a kinrath as soon as the character sits in the
racer, and waits for the pause. The character cannot be hurt in this trial.

The trial ends this pause with the key Z. In a vehicle this is the key for the pause, because the space
bar belongs to the vehicle. With the same key the trial pauses the game for each of the pictures 3 to
5, and it changes the pressed keys before it ends the pause. Between two pauses the trial waits until
the racer has a certain speed, or until it turns fast enough. The way of the racer is therefore almost
the same on a slow computer and on a fast one.

| Picture | What it has to show |
|---|---|
| `1-beside-the-racer` | The racer beside the character. It has no model, so it is three boxes: two long engines in front and a cockpit behind them. It floats 1.4 m over the ground. |
| `2-in-the-racer` | The camera is low behind the racer. The character sits in the open cockpit, and only the upper body is above it. |
| `3-speeds-up` | The word "Paused" is at the top of the screen. The racer is a few metres further ahead. In the dump its speed is more than 4 m/s. |
| `4-turns-left` | The game is paused. The racer leans to the left and points to the left of where it moves. In the dump its speed is more than 5 m/s. |
| `5-boosts` | The game is paused. In the dump the speed is more than 35 m/s, and higher than in the dump before. |
| `6-has-braked` | The game is not paused. The racer stands still or almost still. In the dump its speed is under 5 m/s. |

## Stealth Field (`cloak`)

| Picture | What it has to show |
|---|---|
| `1-in-space` | The courier in open space. The lines at the bottom of the screen have the special part with its key G. The ship has two shields, one in front and one behind. The list `systems.shields` in the dump has room for four, so its first two numbers are more than 0 and the last two are 0. |
| `2-field-is-up` | The line with the key G says "Stealth field works for 19 s", or a similar number of seconds. In the dump every number under `systems.shields` is 0. |
| `3-field-is-still-up` | The same with fewer seconds. |
| `4-field-is-down` | The display has a line with the shields, which charge again. The line with the key G says how many seconds are left until the stealth field is ready. In the dump at least one of the numbers under `systems.shields` is more than 0. |
| `5-field-is-ready-again` | The special part is ready, and the shields are full or almost full. |

## Salvage (`salvage`)

| Picture | What it has to show |
|---|---|
| `1-container` | The screen says "Take the cargo on board" with the key R. The container drifts a few metres in front of the courier, so the courier can hide it. In the dump it is the last one of `crafts`. |
| `2-container-is-gone` | The line about the cargo is gone. In the dump `crafts` has one entry less than before, and `loot.gold` is 150 to 349 higher. |
| `3-rock` | A large rock out of three boxes in front of the courier. |
| `4-mine` and `5-mine-has-exploded` | On the first picture the mine is about 60 m in front of the courier, and the courier can hide it. Then the courier flies closer, and the mine explodes before the second picture. In the dump the hull of the courier is 400 points lower than in the dump `2-container-is-gone`. |
| `6-wreck-field` | Open space with stars. The objects of the wreck field are 12 to 17 km away, which is too far to see them. In the dump `crafts` has about 20 of them. |
| `7-closer-to-the-wrecks` | The courier flies towards the objects with more than 100 m/s. In the dump the nearest one is more than 1 km closer than before. |

## The shuttle of the template `ship` (`shuttle`)

| Picture | What it has to show |
|---|---|
| `1-beside-the-shuttle` | A grey box, which is 10 m long, 6 m wide and 4 m high, stands beside the character on the landing field. |
| `2-in-the-shuttle` | The camera is behind the shuttle. In the dump `seated.seat` is 0. |
| `3-in-space` | The shuttle in open space. The landing field is gone. |
| `4-in-the-room` | The character stands in the room of the shuttle. The room has grey walls, two brown seats and blue boxes for the reactor and the shield generator. Space is behind the windows. In the dump `seated` is `null`. |
| `5-the-other-way` | The other side of the same room. |
| `6-has-walked` | The character stands at another place in the room and is not in a wall. |
| `7-in-the-seat-again` | The camera is behind the shuttle again. |
| `8-the-small-ship` | The second ship of the template in front of the shuttle, which hides its lower half. It is drawn as boxes, and its booster is the engine of a swoop bike. |

## Free Flight (`free-flight`)

The run takes about two minutes. The Ebon Hawk takes off from Citadel Station, flies fast towards
Telos, jumps to Nar Shaddaa and lands there. The mod is `samples/mods/free-flight-tsl`.

The script of the area sets the variable `003EBO_RETURN_DEST` to a place where no ship can be when the
area begins. The trial therefore sets it to 1, which is Citadel Station. The game counts this as a
cheat, so the trial first waits until cheats are allowed.

The game makes an autosave after the takeoff, when the jump has ended, and in the area of the landing
pad. The file `kjk.log` has a line with "autosave owed" for each of them. Some runs have one more,
which the game makes when the fast flight has ended.

| Picture | What it has to show |
|---|---|
| `1-in-the-ebon-hawk` | The character stands in the cockpit of the Ebon Hawk. The screen says "Sit down in the Ebon Hawk" with the key E. Stars are behind the windows. |
| `2-at-the-docks` | The Ebon Hawk from the outside, with stars around it. The screen says "Docked at Citadel Station - Dock Module". |
| `3-takes-off` | The same view. The screen says "Taking off from Citadel Station - Dock Module". |
| `4-in-space` | The Ebon Hawk in open space. The screen has its speed. In the dump `seated.travel` is `null`. |
| `5-flies-fast` | The camera is behind the ship. The screen says "Flying to Telos at" with a speed of a few kilometres per second. |
| `6-in-hyperspace` | Streaks of light around the ship. The screen says "Jumping to Nar Shaddaa" with the seconds that are left. |
| `7-in-another-star-system` | The ship is close above the grey clouds of Nar Shaddaa, which fill the picture. In the dump `seated.travel` is `null`. |
| `8-has-landed` | The ship stands on the landing pad between the dark towers of Nar Shaddaa. |

Delete the folder `samples/trials/my-ship` when you do not need it any more. Git ignores it.
