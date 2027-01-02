# Console commands

Generated from `crates/commands` by `cargo xtask console` (do not edit
by hand). `kjk commands` prints this list; `kjk commands --json`
prints it as JSON.

## Syntax

- Commands are case-insensitive and separated by `;` or newlines.
- Use double quotes (`"..."`) to include spaces in an argument.
- Arguments in `[BRACKETS]` are optional.
- `WHO` is `me` or a party slot number starting at `1` (defaults to your character).
- Headless `--cmds` scripts accept every command below (`docs/RUN.md`).

## Cheats & Permissions

Commands marked **Cheat.** always work on Debug Mode and combat test
maps. In normal play they require cheats to be enabled:

- **Solo:** enabled when Console is bound in Key Mapping, or when
running with `--cmds` or `KJK_CONSOLE=1`.
- **Co-op:** set by the host in the lobby (`Cheats`: `Off`,
`Host only` [default], or `All players`). `warp` and `load` are
always host-only. Players can only edit their own character and
unclaimed companions.
- **Servers:** nobody can cheat on a server that runs with the program
`kjk-server` (`docs/SERVER.md`).
- Using any cheat outside test maps permanently marks the game and
its saves **Cheats used**.

## Menus & Mods

The console also opens at the main menu and in the co-op lobby
(main-menu commands cannot run inside a lobby). Mods can add custom
cheat commands via `kjkconsole.2da` (`docs/MODS.md`); list them with
`mods commands`.

## General

### `help [NAME]`

List available commands. Use "help <command>" for details, or "help all" to include unavailable commands.

Aliases: `?`.

Available: anywhere. Example: `help spawn`

### `find TEXT`

Search commands and creature templates matching TEXT.

Available: anywhere. Example: `find sith`

### `clear`

Clear the console output.

Available: anywhere. Example: `clear`

### `whereami`

Show the current module and your position (in meters).

Available: in-game. Example: `whereami`

### `version`

Show the kjk version.

Available: anywhere. Example: `version`

### `joystick [USE] [CHANGE]`

Set up a joystick, a throttle or pedals for vehicles. With a USE, such as pitch, the game waits for the axis or the button that you move next. "reverse" turns an axis round. "middle" lets a throttle stand still in the middle of its way and go backward below it. "off" takes the axis away. Without a USE, the command lists your devices and what each use has.

Available: anywhere. Example: `joystick pitch`

### `seat WORDS`

Sit down in a seat of the closest vehicle, or change to another seat of the one that you sit in. WORDS is the name of the seat in the record of the vehicle, such as pilot, or its number, such as 1. "seat camera KIND" gives you another camera in every seat. KIND is chase, chase_low, turret, cockpit, orbit or rail. For orbit, three more numbers say how many degrees to the left of the nose and up from the vehicle the camera is, and how many times further away than usual. "seat camera off" brings the camera of the seat back. "seat leave" lets you get up. "seat special" uses the special part of the vehicle, as its key does. "seat part NAME" lets your missiles fly to that part of the vehicle that they are locked on. NAME is the name of a hardpoint, such as engine_left. "seat part" lets them fly to the whole vehicle again.

Available: in-game. Example: `seat camera orbit 90 10 1`

## Character

### `god`

Toggle god mode (invulnerability) for your character.

Aliases: `invulnerability`, `arena god`.

Available: in-game. Cheat. Example: `god`

### `level CLASS LEVEL [SECOND] [SECONDLEVELS]`

Rebuild your character at total level LEVEL in CLASS, auto-picking feats, powers, and skills. Optionally split SECONDLEVELS into a second class (SECOND). Pass class names or IDs from classes.2da.

Aliases: `setlevel`, `arena level`.

Available: in-game. Cheat. Example: `level 3 20 9 5`

### `attribute NAME SCORE [WHO]`

Set an attribute (strength, dexterity, constitution, intelligence, wisdom, charisma) for yourself or party member WHO.

Aliases: `arena ability`, `setstrength`, `setdexterity`, `setconstitution`, `setintelligence`, `setwisdom`, `setcharisma`.

Available: in-game. Cheat. Example: `attribute strength 18`

### `skill NAME RANKS [WHO]`

Set skill ranks (computer, demolitions, stealth, awareness, persuade, repair, security, treat) for yourself or party member WHO.

Aliases: `arena skill`, `setcomputeruse`, `setdemolitions`, `setstealth`, `setawareness`, `setpersuade`, `setrepair`, `setsecurity`, `settreatinjury`.

Available: in-game. Cheat. Example: `skill security 10`

### `alignment VALUE [WHO]`

Set alignment (0 = full Dark Side, 100 = full Light Side) for yourself or party member WHO.

Aliases: `arena alignment`.

Available: in-game. Cheat. Example: `alignment 100`

### `restore`

Reset your character to the Debug Mode default with full Vitality and Force.

Aliases: `arena restore`.

Available: Debug Mode / combat test maps. Cheat. Example: `restore`

### `down DEATH`

Play death animation DEATH (1-19) on your character. You stand back up after 7 seconds.

Aliases: `arena down`.

Available: Debug Mode / combat test maps. Cheat. Example: `down 4`

### `giveitem TEMPLATE [COUNT]`

Add an item (TEMPLATE) to party inventory, optionally specifying COUNT.

Available: in-game. Cheat. Example: `giveitem g_w_lghtsbr01 2`

### `givecredits AMOUNT`

Add AMOUNT credits to the party (capped at 9,999,999).

Available: in-game. Cheat. Example: `givecredits 500`

### `addexp AMOUNT`

Add AMOUNT XP to the party.

Aliases: `addxp`.

Available: in-game. Cheat. Example: `addexp 2000`

### `addlevel`

Give the party enough XP for your next level.

Available: in-game. Cheat. Example: `addlevel`

### `heal [WHO]`

Restore full Vitality and Force to party member WHO, or to everyone you control.

Available: in-game. Cheat. Example: `heal`

## World

### `kill [TAG]`

Kill your current target, or the nearest creature matching TAG. Triggers death scripts normally. Cannot kill party members or plot-essential NPCs.

Available: in-game. Cheat. Example: `kill`

### `setglobal NAME VALUE`

Set global variable NAME to VALUE. For boolean globals, 0 = false and any other value = true.

Available: in-game. Cheat. Example: `setglobal K_SWG_HELENA 1`

### `runscript RESREF [WHO] [PARAMETERS]`

Run script RESREF on the module, or on party member WHO. In KOTOR 2, pass up to 5 integers and a trailing string after WHO (read via GetScriptParameter / GetScriptStringParameter).

Available: in-game. Cheat. Example: `runscript k_sup_gohawk`

### `spawn TEMPLATE`

Spawn a hostile creature (TEMPLATE) in front of you.

Aliases: `arena spawn`.

Available: in-game. Cheat. Example: `spawn g_sithtroop01`

### `vehicle NAME [PILOT] [COUNT]`

Put a vehicle (NAME) in front of you. NAME can also be a set of parts for a vehicle, such as courier_scout. With PILOT, such as regular, an enemy flies it. With COUNT there are so many enemies, and they fly as a squad.

Available: in-game. Cheat. Example: `vehicle speeder_bike`

### `wingman NAME PILOT [COUNT]`

Put a vehicle (NAME) with an AI pilot (PILOT) who fights on your side into the area. COUNT is how many of them there are. They follow the ship that you sit in. The wing command gives them orders.

Available: in-game. Cheat. Example: `wingman courier regular 2`

### `wing ORDER`

Give an order to the AI pilots who follow your ship. "free" lets them attack the enemies that they find. "follow" keeps them in the formation. "attack" sends them to the target of your missiles, or to the enemy in front of you. "hold" makes them stay where they are.

Available: in-game. Example: `wing attack`

### `helm ORDER [PERCENT] [METRES]`

Let the ship that you sit in fly by itself. "course" turns it to where you look, and it flies on. "front", "left", "right" and "rear" keep that side of the ship to the target of your missiles, or to the ship in front of you. METRES is how far away your ship stays from it. With 0 it stays as far away as it is now. PERCENT is how much of its top speed it uses, and without it that is 50. "off" ends the order, and so does steering by hand.

Available: in-game. Example: `helm left 50 3000`

### `voyage ORDER [PLACE]`

Let the ship that you sit in travel through the galaxy. "cruise" is a fast flight through the star system. With PLACE, such as dantooine, the ship flies there by itself. Without it the ship flies to where its nose points. "jump" brings the ship to a PLACE in another star system. PLACE can also be the star system itself. "land" brings the ship down to a PLACE where ships can land, such as dantooine_courtyard. With the name of a planet or a station it lands at the first such place there. The ship has to be close to the planet or to the station that has the place. "launch" brings a ship that stands in such a place back into space. "stop" ends the flight, or the charge before it. A jump cannot be stopped.

Available: in-game. Example: `voyage jump tatooine`

### `skiptime MINUTES`

Move the clock of the campaign forward by MINUTES. Characters, fights and conversations do not change. Mods hear of it, for example an economy whose prices go on. In co-op the host has to enter this command too. When players are in several areas, somebody in each of these areas has to enter it. All of them have a minute for it. The clock then moves by the shortest time that somebody asked for. Some projects do not allow it.

Available: in-game. Example: `skiptime 480`

### `challenge ANSWER`

Answer a duel or a war that somebody asks you to join. "accept" accepts the oldest one that waits for your answer, and "refuse" refuses it. "giveup" gives up every duel and every war that you are in.

Available: in-game. Example: `challenge accept`

### `refit PARTS`

Give the vehicle that you sit in other parts. PARTS is a set of parts for it, such as courier_scout. The name of the vehicle itself brings its usual parts back.

Available: in-game. Cheat. Example: `refit courier_scout`

### `clearfoes`

Remove all non-party creatures from the map.

Aliases: `arena clear`.

Available: Debug Mode / combat test maps. Cheat. Example: `clearfoes`

### `shake [STRENGTH] [REACH] [SECONDS] [X] [Y] [Z]`

Shake the ground where you stand, or at X Y Z. STRENGTH 1 is the step of an animal of 50 tonnes. REACH is in metres.

Available: in-game. Example: `shake 1.5 70 2.5`

## Session

### `warp MODULE [ARRIVAL]`

Load MODULE (optionally at door/waypoint ARRIVAL). From the main menu, starts a new game there with a default character. Marks the save as Cheats used.

Available: anywhere. Cheat. Example: `warp tar_m02aa`

### `sandbox`

Launch the Debug Mode combat sandbox.

Available: main menu. Example: `sandbox`

### `space [HOST]`

Start on a landing pad beside a space station, with a ship that can fly to other planets and star systems. "space host" lets other players join. This game cannot be saved.

Available: main menu. Example: `space`

### `saves`

List saved games and their IDs, newest first.

Available: anywhere. Example: `saves`

### `load NUMBER`

Load a saved game by ID (run "saves" to list IDs).

Available: anywhere. Example: `load 0003`

### `mods [COMMANDS]`

List active override folders and Steam Workshop mods in load order. Use "mods commands" to list custom mod commands and any skipped kjkconsole.2da rows. Use "mods costs" to list the simulation time, fuel, events and network bytes of each mod with code.

Available: anywhere. Example: `mods costs`

### `reloadvehicles`

Read the vehicles, parts, handling numbers and animations of your mods from their files again. The game goes on where it is with the new numbers. It works in a game that you play alone.

Available: in-game. Example: `reloadvehicles`

### `host [NUMBER]`

Open a co-op lobby for a new game or saved game NUMBER.

Available: main menu. Example: `host 0003`

### `join ADDRESS [NAME]`

Join a co-op game at ADDRESS (IP, host:port, or Steam friend), optionally setting your NAME.

Available: main menu. Example: `join 192.168.1.20`

## Command scripts

### `wait FOR`

Wait for a duration (2s, 500ms), frame count (30f), or state (world, loading, loading_screen).

Available: --cmds scripts only. Example: `wait world`

### `await WORDS`

Wait until a DumpFacts JSON pointer matches OP VALUE (optional timeout, default 30s). With `or ui ...` at the end a timeout runs this ui command and the script goes on.

Available: --cmds scripts only. Example: `await /rtwp/round/in_combat == true 10s`

### `screenshot [NAME]`

Save the next settled frame as NAME.png in the run folder.

Available: --cmds scripts only. Example: `screenshot hall`

### `film TIME [NAME] [FPS]`

Capture every frame for TIME (real time) as raw RGB to NAME.rgb. With FPS (like 30fps, from 16 to 120), the game's time moves exactly 1/FPS of a second for each frame, and the film clock starts again at 0.

Available: --cmds scripts only. Example: `film 80s pad 30fps`

### `roll NAME FPS`

Record every rendered frame to NAME.rgb while the next script commands run. Game time moves 1/FPS of a second for each frame (16fps to 120fps). End it with "cut". Only one roll can run at a time, with no "film" inside it.

Available: --cmds scripts only. Example: `roll hud 60fps`

### `cut`

End the roll. Game time follows real time again. The command finishes when all frames and NAME.txt are written.

Available: --cmds scripts only. Example: `cut`

### `path FILE`

Move the camera along the keys of FILE on the film clock, which starts at 0, or let it go with "path off".

Available: --cmds scripts only. Example: `path keys.txt`

### `dump [NAME]`

Dump current run state to NAME.json in the run folder.

Available: --cmds scripts only. Example: `dump after`

### `camera WORDS`

Move camera to x y z (meters) with yaw and pitch (degrees), plus optional FOV.

Available: --cmds scripts only. Example: `camera 20 20 1.5 90 0 60`

### `sun WORDS`

Move the area's first sun: the way toward it as x y z.

Available: --cmds scripts only. Example: `sun -0.1 -1 0.2`

### `anim SECONDS`

Freeze animation and game time at SECONDS, or resume with "anim run".

Available: --cmds scripts only. Example: `anim 2.5`

### `tick TICK`

Step simulation to TICK and pause, or resume with "tick run".

Available: --cmds scripts only. Example: `tick 400`

### `module MODULE [ARRIVAL]`

Load MODULE (optionally at ARRIVAL) and wait until it finishes loading.

Available: --cmds scripts only. Example: `module end_m01ab`

### `travel MODULE [ARRIVAL]`

Start loading MODULE (optionally at ARRIVAL) without waiting.

Available: --cmds scripts only. Example: `travel end_m01ab`

### `record WORDS`

Record a video: NAME FROM TO FPS (game time in seconds).

Available: --cmds scripts only. Example: `record walk 1.5 5.5 30`

### `clip WORDS`

Record a video from now: NAME SECONDS FPS.

Available: --cmds scripts only. Example: `clip fight 9 12`

### `size WIDTH HEIGHT`

Resize a headless frame to WIDTH x HEIGHT pixels (0 0 simulates a minimized window).

Available: --cmds scripts only. Example: `size 1920 1080`

### `quit`

Exit the run with status 0.

Available: --cmds scripts only. Example: `quit`

### `crash`

Trigger a deliberate panic to test crash reporting.

Available: --cmds scripts only. Example: `crash`

### `ui WORDS`

Send a UI test command (e.g. "ui open inventory", "ui press BTN_OK"). See docs/UI.md.

Available: anywhere. Example: `ui open inventory`

### `vfx WORDS`

Play a visualeffects.2da row on a tagged creature for a duration, with an optional beam source tag.

Available: in-game. Example: `vfx 2007 end_trask 9`

### `rtwp [SUB] [STATE]`

Toggle or configure the Classic KOTOR RTwP diagnostic overlay (`rtwp debug [on|off]`).

Available: anywhere. Example: `rtwp debug on`
