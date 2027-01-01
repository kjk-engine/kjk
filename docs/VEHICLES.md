# Vehicles and ships

A vehicle is a record, like an item or a Force power that a mod adds. The record
has the hull, the seats and the name of a handling record. The handling record
has the numbers for speed and turning. kjk comes with the speeder bike, the
courier, the freighter, the frigate, two kinds of pods and a small station, and all of them are such records
(`crates/vehicle_builtin/records/`). A mount is a creature that characters ride.
It has a record of its own kind.

The first parts of this page are for players and for people who make mods. The
rest, from "The crates" on, is for people who work on kjk.

## Trying it out

`kjk play --stage space` starts on a landing pad in open space. A courier floats
beside the pad, and a waystation is about 600 m away. Press the use key near the
ship to sit down in the pilot's seat. The view then turns to where the ship points.
In any other area the console command `vehicle speeder_bike` puts a speeder bike in
front of the character. The display for a character on foot, with the action bar and
the portraits, is hidden while the character sits in a vehicle. When the character sits in
a ship, a small vehicle or object from the console appears outside of the hull of this
ship. The console refuses a vehicle that cannot move in the area. A character can get into
a vehicle from any side of its hull. Ground vehicles need ground. A ship flies in space,
and also in air when it has a handling record for air, as the courier does.

The first column has the names of the keys in the options of the game.

| Key | Ground vehicle | Ship |
|---|---|---|
| Mouse | Where the vehicle turns to | Where the ship turns to |
| Forward, Backward | Throttle and reverse | Throttle and reverse |
| Strafe left, Strafe right | Turn | Move to the side |
| Jump | Jump | Move up |
| Crouch (hold) | Brake | Move down |
| Walk | Boost | Boost |
| Attack, Alt attack | Fire the guns | Fire the guns. On the courier, Attack fires the lasers and Alt attack fires a missile. |
| Aim | Aim a pistol in an open seat | Lock the missiles on the ship that is closest to the crosshair |
| Lock-On | | Pick another target for the missiles |
| Swap camera shoulder | | Aim at the next part of the target, with guns and with missiles. After the last part comes the whole ship again. |
| Stealth mode | | Switch the flight assist off while the key is held |
| Low ready or holster weapon | Take the pistol out or put it away, in an open seat | Dock, and leave the dock port again |
| Block (Advanced rules) | | Put the landing gear out while the key is held, in space |
| Kick | Use the special part, such as an afterburner | Use the special part, such as an afterburner |
| Next feat attack | Use the countermeasures | Use the countermeasures, such as chaff against missiles |
| Saber throw/kata/ranged feat | | Use an object in space, such as taking a cargo capsule on board |
| Use | Leave the seat | Leave the seat |
| Action bar slot 1 to 6 | Change to the seat with this number | Change to the seat with this number |
| Action bar slot 7 to 10 | Give more power to the engines, the shields, the weapons or the systems | Give more power to the engines, the shields, the weapons or the systems |
| Next Form | | Order your squad to attack |
| Switch weapons | | Let every ship of your squad choose its own enemy |
| Left hand | | Order your squad to follow you |
| Right hand | | Order your squad to stay where it is |
| Power wheel | | Let the ship fly on by itself to where you look, or end its order |
| Saber style or pistol grip | | Let the ship keep one of its sides to the target. Each further press takes the next side. |
| Swap to previous interaction, Swap to next interaction | | Choose where the ship flies to, in a game with travel |
| Switch party leader | | Set out for the chosen place, in a game with travel |
| Security, held for one second | | Leave the ship in an escape pod |
| Follow the next (watching) | Open the vehicle screen | Open the vehicle screen |

"Follow the next (watching)" is the N key on a keyboard. The section "The vehicle screen" explains
what the screen does.

These keys are the same in every combat mode. The classic combat mode uses many of them for
itself on foot, frees the mouse pointer and has a camera of its own. While the character
sits in a vehicle, all of these belong to the vehicle, and the screen of the classic mode is
hidden (`ActiveModeCapabilities::seated` in `crates/game/src/combat_modes.rs`). On foot, the
use key gets the character into the vehicle that the screen offers, or repairs it. While the mode
has a target selected and the character is close enough to use it, the use key uses this target
instead, and the screen offers no vehicle. A companion who follows the player is an exception.
Beside a vehicle, the use key gets the character into the vehicle also while such a companion is
selected, and a click on the companion begins the talk. With the controls preset "Classic KOTOR",
the key E picks the next target. When the screen offers a vehicle or a repair there, E does that
instead, and a click uses the target.

On foot, the space bar pauses the game in this mode and lets it go on. In a vehicle the
key Z does this ("Pause" in the options), also after the game has paused by itself because an
enemy came into sight. The space bar ends such a pause in a vehicle too, and so does RB on a
controller. They do not start a pause there, because the space bar is the key for a jump or for
moving up, and RB orders a ship to fly on by itself. The press that ends the pause does nothing
else.

The mouse wheel moves the camera closer or further away in a seat whose camera is `orbit`. The
section "The cameras of a seat" explains the cameras.

In a vehicle with more than six seats the keys 7 to 10 change to those seats first. The
lines at the bottom of the screen show the keys of the parts, when each part is ready
again, how the power is shared, and which parts do not work.

### The vehicle screen

The key N opens this screen in every seat of a vehicle, and it closes the screen again. The key does
nothing while another screen is open above this one. The screen also closes when the character
leaves the seat. In a game that one person plays alone, the world
stands still while the screen is open. The screen has three pages.
The pilot's display names the key while the ship is at a dock port, and while the player leads
a squad.

**Crew** lists the seats and who sits in them. Choose a seat and a companion, and the companion
takes the seat. A companion who is outside walks to the vehicle and gets in. In a ship that
characters can walk in, the companion can be in any room and sits down at once. The page can also
tell a companion to get up. The companion then gets out of the vehicle, or stands in the room
beside the seat. These rules apply.

- A companion cannot take the seat of the pilot, a seat that is taken, or a seat that is shut for
  the companion.
- A companion can take only a seat of the vehicle that the player sits in.
- Only the first player can give these orders, and only to companions whom nobody plays.
- The companions get out by themselves when the last player leaves the vehicle.

**Squad** lists the ships of the player's squad. The player can order one ship, or the whole squad,
to attack, to choose its own enemies, to follow, or to stay where it is. An order for one ship
stays until the ship or the whole squad gets another order. Only a player who commands the ship
that leads the squad can give these orders. A gunner of that ship cannot give them.

A player commands a vehicle from a seat with the channel `flight` or `helm`. This is the seat of the
pilot, and in a large ship also the seat of the captain.

**Parts** lists the places for parts of the vehicle. While the vehicle is at a workshop, the player
can buy another part for a place, or sell the part that is there. A ship is at a workshop while it is
docked at a station that has one, such as the waystation. A vehicle on the ground is at a workshop
while it stands beside one. The console command `vehicle workshop` puts a workshop on the ground. It
reaches the vehicles that are up to 7 m away from its middle. The workshop takes the old part for a
share of its price, and for less when the part is damaged. The rule `vehicles.workshop.trade_in` sets
this share. A part that does not fit is shown with the reason. A place that must have
a part cannot be emptied. Only a player who commands the vehicle can change its parts. A passenger or
a gunner sees the parts and cannot buy or sell one. The same is so for a player who controls the
vehicle from a distance. For a crafted part the page
says which numbers of the vehicle it changes and by how much. For a crafted part in the workshop the
page says which numbers such a part can change and how far each change can go.

### Travel to other places

Ships can leave the space stage. There are four ways to start it:

- The button "Space" in the options of the main menu starts it for one player. The console
  command `space` at the main menu does the same.
- `kjk play --stage space` starts it for one player from the command line.
- The console command `space host` at the main menu starts it with room for four players. The
  others join as in every game that a player hosts.
- `kjk host --stage space` does the same from the command line. `--seats` sets the number of
  players.

The stage has the ships, the scripts and the creatures of one game. It is the game of the profile
that `--profile` names, and otherwise KOTOR, or KOTOR 2 when only KOTOR 2 is installed.

A host runs inside of the player's program for this (`kjk_game::own_host`), and the player's
own game joins it. The stage cannot be saved. The run folder gets recordings of the last hour
([`docs/RUN.md`](RUN.md), "The run folder"). The options of `kjk play` for scripts, such as
`--moves`, `--aim`, `--at`, `--hostile`, `--ally` and `--replay`, start the stage without such a
host. No ship can leave it then.

`kjk net host-space` is a host without a picture. It is only in a build with the checks (`cargo
kjk-probes`). Players join it with `kjk join`. With `--lan`, players on other computers can join
too.

The space stage counts as an area of the station that is beside it. It has a landing
field next to the pad with four landing places. The pilot of a ship chooses an order with the
keys for the previous and the next interaction, which are the comma and the period on a
keyboard. The key that switches the party leader gives the order, which is Tab on a keyboard.
While nothing is chosen, this key still switches the leader.

- A ship in the area can take off. It comes out in open space beside the station.
- A ship in space can land at the nearest planet or station. It can fly fast to every planet,
  moon and station of the star system, or straight ahead. It can jump to
  the 20 nearest star systems.
- Every planet, moon and station without a ship's hull has a landing port in this game. The planets
  and moons of the generated star systems have one too. A port
  is a flat field with 16 landing places. The ports are those of `kjk-server`
  (`docs/SERVER.md`). A port on a planet or a moon has day and night.
- A ship can also land in the areas of the game whose records have landing places
  (`docs/STAR-SYSTEMS.md`, "Landing and taking off"). The area loads while the ship flies down. The player can
  get out and walk around. Doors and scripts that lead to another area do nothing in this game,
  so the player flies away with the ship again.
- A ship that prepares for a journey or flies fast can stop.

When the ship cannot go there, the player reads why. For example, a ship has to fly away from
a planet before it can jump. The crew stays in its seats during the whole journey.

The console command `voyage` gives the same orders. Examples are `voyage launch`,
`voyage cruise halvane_waystation` and `voyage stop`.

With `kjk net host-space --no-traffic` no other ships fly through the star systems. With
`--record` that host keeps recordings of the last hour in its run folder.

The courier, the freighter and the frigate have rooms inside. While such a ship flies in open space,
everybody on board can leave the
seat with the use key and walk about in the ship. The windows show space, the star and the other
ships. A ship that nobody steers comes to a stop. If it should fly on, give it an order before
you get up, for example with the key "Power wheel". A journey to another place also goes on
without a pilot in the seat. To sit down again, go to a seat and press the use key.

The console command `vehicle courier regular` calls a second courier with an enemy
pilot. The command `refit courier_scout` puts other parts into the courier that you sit in.
It then has ion cannons, a missile launcher, a sensor cloak and a shield overcharger. `refit courier`
brings the usual parts back. A ship with no hull points left is out of action. It no longer steers or
fires. In space it drifts on, and in air it falls down.

The command `wingman courier regular 2` calls two friends who fly with you as a squad.
`wing follow`, `wing attack`, `wing free` and `wing hold` give them orders, and so do
the keys in the table. With `wing attack` the squad attacks the target of your missile
lock. Without a lock it attacks the enemy that is closest to the direction of your nose.

The command `vehicle freighter` calls a freighter with two gun turrets. While nobody
sits in a turret's seat, a member of the crew fires it. Change to the seats 3 and 4 to
fire the turrets yourself. A turret turns to where you look.

The command `vehicle frigate` calls a capital ship in open space. It is 190 m long and
has three heavy turrets on each side. Its crew fires them. Such a ship turns slowly, so
its captain orders where it flies. With the key "Saber style or pistol grip" the ship keeps its left
side to the target and stays as far away as it is now. The target is the ship that your missiles
are locked on. Without a lock it is the ship that is closest to the direction of your
nose. The console command `helm left 50 3000` does the same with half of the top speed
and 3,000 m between the two. `helm course` lets the ship fly on to where you look, and
`helm off` ends the order. While the ship has an order you can look around, change your
seat or get up. The order ends when somebody presses a key that moves the ship.

The frigate also has a tractor beam. The key for the special part switches it on for 20 s.
It pulls a ship that is up to 400 m away from the airlock on the left side. The key that
docks lets the ship go again.

Four ships of the games are vehicles too. A campaign with flights has the Ebon Hawk where the story
has it ([`STAR-SYSTEMS.md`](STAR-SYSTEMS.md), "The ships of the story"). Everywhere else
`vehicle ebon_hawk` calls it, in both games.
In KOTOR, `vehicle leviathan` calls the Leviathan, which is 600 m long. In KOTOR 2,
`vehicle harbinger` calls the Harbinger with 300 m, and `vehicle ravager` calls the Ravager with
1,200 m. The games have a model of the Ebon Hawk alone, so kjk draws the other three from shapes. The insides of these ships are the areas of the games. A campaign with flights
opens them, and in the space stage nobody can stand up in these ships.

The command `vehicle boarding_pod` calls a pod with room for six. It breaks into the
courier, the freighter and the frigate at the places that these ships have for that.

The command `vehicle cargo_capsule` puts a cargo capsule in front of the ship. Fly closer than 40 m
to it and press the key "Saber throw/kata/ranged feat", which is R. The capsule is then gone. The
player gets nothing for it from kjk itself, because a mod decides what is in the capsule.

The courier has two escape pods, the freighter four and the frigate six. A pod takes one
character, and it works only in space. It also works when the ship is out of action. Hold the
key "Security" for one second in any seat to leave the ship. A line on the screen says so when
less than a quarter of the hull is left. The pod flies up to 60 m/s. It can dock at a station,
and AI pilots do not attack it.

### Repairs

A damaged part works worse, and a broken part does not work at all. There are four ways
to repair a part.

- A character walks to the place for the part and holds the use key. The screen says so
  when the character is close enough. The place is outside of a small ship, or in the
  engine room of a ship that characters can walk in.
- A crew member in an engineer's seat repairs the part that is damaged the most. This
  needs no key. The freighter and the frigate have such a seat. In the frigate a member of
  the ship's own crew works there while the seat is empty. This member stops when the ship is out
  of action. A character can still repair the engines or the reactor then, and the ship works again.
- A station with a workshop repairs everything of a docked ship. The waystation is one.
- A workshop on the ground repairs everything of a vehicle or a ship that stands beside it. The
  vehicle has to stand almost still. The rule `vehicles.workshop.stands_m_s` is the highest speed at
  which the workshop still works on it. A workshop on the ground does not work in open space.

A crew cannot repair a part completely, and it cannot repair the hull. Only a workshop can do that.
The rule `vehicles.repair.field_most` says how far a crew can repair a part. The skill Repair makes a
character faster. The sections "Repairs" and "Workshops" of [`RULEBOOK.md`](RULEBOOK.md) have the
numbers.

### Joysticks

A joystick, a throttle or pedals can steer every vehicle. No two of these devices have
their axes in the same order, so you show the game what each axis does. Open the
console and type `joystick pitch`. The game then says what to do, which is to pull the
stick back in this case. It waits 15 seconds for the axis that moves. `joystick`
without anything after it lists the devices and what is set up.

| Use | What it does |
|---|---|
| `pitch`, `yaw`, `roll` | An axis that turns the vehicle. |
| `throttle` | A lever for the speed. At its back end the vehicle stands still. |
| `side`, `lift` | An axis that moves a ship to the side, or up and down. |
| `fire`, `altfire`, `boost`, `assist`, `dock`, `leave`, `up`, `down` | A button that does the same as the key for it. |

Three words can follow a use. `joystick pitch reverse` turns an axis round.
`joystick throttle middle` makes the vehicle stand still with the lever in the middle
of its way, and go backward with the lever behind that. `joystick yaw off` takes the
axis away again. The settings file keeps all of this, with the name of each device.

A joystick turns a ship directly, so the ship can fly loops and rolls. The camera
turns with the ship while the joystick steers. As soon as the mouse moves, the ship
follows the view again. On foot, a device that is set up works as a controller.

## Making a vehicle

This command makes a small mod with a speeder bike for two characters.

```sh
kjk mod new my_speeder_mod --template vehicle
```

Two more templates make other mods of this kind. `--template rover` makes a rover
with four wheels, and `--template mount` lets characters ride the banthas of the
games.

The mod has two record files. `records/speeder.rec.toml` is the vehicle.
`records/handling.rec.toml` is how it moves. Four commands help while you change
them.

| Command | What it does |
|---|---|
| `kjk mod check my_speeder_mod` | It checks every field. An error names the file, the line, the record and the field, and it says which values are allowed. |
| `kjk mod drive my_speeder_mod` | It drives the vehicle without the game. It prints the top speed, the way to a stop and the turn rates. |
| `vehicle my_speeder` in the console | It puts the vehicle in front of your character. |
| `reloadvehicles` in the console | It reads the record files again while you play. The area loads again, and the game goes on from the same moment with the new numbers. It works only in a game that you play alone. |

A mod can also change a vehicle of kjk or of another mod. The record then has
the ID of that vehicle and only the fields that change. Seats and hardpoints have
names, so two mods can change two seats of the same vehicle.

```toml
schema = 1
record = "kjk.vehicles:handling/speeder_hover"

[fields]
top_speed_m_s = 60.0
```

kjk Studio has an editor for vehicles. `kjk-studio vehicle my_ship` opens the mod in the
folder `my_ship`. It shows a vehicle from three sides with its model behind it, and its
seats, hull boxes, hardpoints and the boxes of its room can be moved with the mouse. The
[guide of kjk Studio](modding-sdk/studio/GUIDE.md#vehicles-and-ships) explains it.

### Fields of a vehicle

All distances are in metres from the middle of the vehicle. The first number is
forward, the second is to the left and the third is up.

Every vehicle needs `name` and `mass_kg`. All other fields can be missing.

| Field | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `model` | The model from the game's files. A vehicle without a model is drawn from the shapes in `outside`, or as the boxes of its hull when it has none. |
| `outside` | The shapes of a vehicle without a model ("The outside of a ship without a model" below). |
| `model_at`, `model_turn_deg` | Where the model is, seen from the middle of the vehicle, and how it is turned. Use them when the model's own origin or front is somewhere else. |
| `mass_kg` | The mass without any parts, in kilograms. It is more than 0. Heavy parts make the vehicle speed up more slowly. |
| `max_mass_kg` | The most that the vehicle and its parts can weigh together, in kilograms. Heavier parts are refused. Without this field there is no limit. |
| `hull` | A list of boxes. `at` is the middle of a box and `half` is half its length, width and height. A box needs both. `turn_deg` turns it: yaw, pitch and roll in degrees. Shots and other vehicles meet these boxes. |
| `collision` | A list with the baked shapes of a large ship or a station, for a hull with hangars or trenches in it. See "The shape of a large ship". |
| `tuning` | The handling record for each medium: `air`, `vacuum` and `water`. A vehicle cannot move in a medium that has no record. The area around it says which medium there is ([`STAR-SYSTEMS.md`](STAR-SYSTEMS.md#landing-and-taking-off)). |
| `hull_points` | How much damage the hull takes. It is 0 when the record does not say, and then nothing can damage the vehicle. |
| `least_hull_points` | Damage never leaves the hull with fewer points than this, so a vehicle with this field is never destroyed. Its parts can still break. It is for places that the story of a game needs, such as its stations. It cannot be used together with `disabled_by = "parts"`. It is 0 without this field. |
| `armour` | How strong the hull is: `light`, `medium`, `heavy` or `capital`. Each kind of damage says how much it does to each of them. The default is `medium`. |
| `shield_sides` | With `front_rear` the vehicle has a shield at the front and one at the rear. With `quadrants` it has four, with one at the left and one at the right as well. The default is `front_rear`. |
| `disabled_by` | What puts the vehicle out of action. With `hull` it is a hull without points. With `parts` it is the loss of every part in a hardpoint that has `required = true`. Each of these hardpoints then needs the field `half`. The default is `hull`. |
| `sensors_m` | How far the sensors reach, in metres. A vehicle with 0 has none, and it cannot lock a missile on anything. The default is 0. |
| `signature` | How easy it is to find the vehicle. The sensors of others find it from `sensors_m` times this number on. The default is 1. |
| `seats` | The seats, each under its own name. |
| `wheels` | The wheels, each under its own name. Only vehicles with the handling model `wheeled` have them. |
| `path` | The ID of the path that the vehicle follows. Only vehicles with the handling model `rail` have one. |
| `hardpoints` | The places for parts, each under its own name. |
| `loadout` | The part that a new vehicle has in each hardpoint. |
| `autopilot`, `on_disconnect`, `despawn_after_s`, `disconnect_by` | The AI pilot of the vehicle, and what happens when the pilot loses the connection. See "AI pilots". |
| `helmsman` | The record of the kind `pilot` that carries out the orders of a player. Without this field it is `kjk.vehicles:pilot/helmsman`. See "Orders for a ship". |
| `inside` | The inside of a ship. It has rooms with windows and furniture, or it is an area of the game. See "The room inside of a ship" and "An area as the inside of a ship". |
| `repairs_docked` | With `true` the vehicle has a workshop. A workshop repairs the ships that are docked there. Players can also buy and sell parts there. The default is `false`. |
| `workshop_m` | How far a workshop on the ground reaches, in metres. The number is more than 0 and at most 200. The workshop repairs the vehicles and the ships that stand there, and players can buy and sell parts. The hull of a vehicle has to be so close to the middle of the workshop. Any vehicle can have such a workshop, so it can also be a truck. Without this field there is none. |
| `adrift` | The object in which somebody drifts who leaves the vehicle in space without an escape pod. Without this field it is `kjk.vehicles:object/person_adrift`. See "People who drift in space". |
| `engine_sound` | The sound of the engine. It is the name of a sound file of the game, or `ion`, `repulsor` or `motor`. See "The sounds of vehicles". |
| `breaks_up_ms` | How long the vehicle stays in space after it was put out of action. Then it breaks up. Without this field it never does. See "Escape pods and wrecks". |
| `breaks_up_sound` | The sound of a vehicle that breaks up. It is the name of a sound file of the game. |
| `breaks_up_empty` | With `true` the vehicle also breaks up when it still works and nobody is in it. It needs `breaks_up_ms`. The default is `false`. |
| `spared` | With `true` AI pilots and AI gunners leave the vehicle alone. The default is `false`. |
| `scripts` | The scripts of a KOTOR mod (NWScript) that run when something happens to the vehicle. The events are `entered`, `left`, `damaged`, `disabled`, `destroyed`, `docked` and `undocked`. The name of a script has 1 to 16 letters, digits and underscores, without the ending `.ncs`. See [`modding-sdk/vehicle-scripts.md`](modding-sdk/vehicle-scripts.md). |

### The most that a record can have

A record with more than this is refused, and the message names the field. The limits keep a mod from using
up the memory of a server. No record of kjk comes close to them.

| Field | The most |
|---|---|
| `hull` | 256 boxes |
| `collision` | 64 files |
| `seats` | 64 seats, each with 32 `exits` |
| `hardpoints` | 128 hardpoints |
| Places on parts | 4,096 for one vehicle. Every place of every part counts for each hardpoint that takes the part. All vehicles together can have 262,144. |
| `inside` | 2,048 boxes, 128 rooms, 512 doorways and windows together, and 8,192 shapes of the furniture. Each doorway and each window cuts the walls around it into more boxes. The insides of all ships together can have 1,048,576 boxes and shapes. |
| `inside.area` | 64 areas |
| `solids` and `shapes` of a piece of furniture | 256 each |
| `points` of a path | The curve can have 65,536 places, which are about 1 m apart. The curves of all paths together can have 1,048,576. |
| `groups` of a fight | 32 ships in one group and 512 ships in all groups |

The size of a box, which is `half`, has to be more than 0 for a hull and for a hardpoint. `radius_m`,
`length_m` and `width_m` of a shot and `row_m` of a formation cannot be less than 0.

### The outside of a ship without a model

A vehicle without a model of the game can have a list of shapes. The game then draws these and not the
boxes of the hull. Shots and other vehicles still meet the hull, so the shapes should be about as large as
the hull is.

```toml
outside = [
    { at = [0.0, 0.0, 0.0], half = [9.0, 3.0, 2.0], front = [0.5, 0.4], color = [0.4, 0.45, 0.5] },
    { at = [-9.2, 1.5, 0.0], half = [0.4, 1.0, 1.0], kind = "cylinder", glows = true, color = [0.5, 0.7, 1.0], both_sides = true },
]
```

Every shape needs `at` and `half`.

| Field | Meaning |
|---|---|
| `at` | The middle of the shape in metres from the middle of the vehicle. X is the front, Y is the left side and Z is up. |
| `half` | Half of its length, its width and its height in metres. |
| `kind` | `box`, `cylinder` or `ring`. It is `box` when it is missing. |
| `along` | The direction of a cylinder or a ring from one end to the other: `x`, `y` or `z`. It is `x` when it is missing. |
| `front` | How wide and how high the front is, as a share of the rear. Each number is from 0 to 4. `[1.0, 0.0]` makes a wedge from a box. It is `[1.0, 1.0]` when it is missing. |
| `turn_deg` | How the shape is turned: yaw, pitch and roll in degrees. |
| `color` | Red, green and blue, each from 0 to 1. It is `[0.45, 0.48, 0.53]` when it is missing, which is a grey. |
| `glows` | With `true` the shape glows in its colour, such as a row of windows or an engine. It is `false` when it is missing. |
| `both_sides` | With `true` the ship has the same shape on its other side too. It is `false` when it is missing. |

A shape that does not glow has plates of slightly different brightness. All shapes of one colour are drawn
together, so a ship with few colours takes less time. A vehicle can have 512 shapes. Do not let the
surfaces of two shapes lie in one plane at the same place, because they flicker there. The group
`outside of ships` of `kjk sim probes` compares the size of the shapes with the hull.

The courier, the frigate, the waystation, both pods, the Leviathan, the Harbinger and the Ravager have such
an outside. Citadel Station, the mine of Peragus, Yavin Station and the Star Forge have one too. `kjk play --stage ship:leviathan` shows one of them, or any other vehicle. The Harbinger,
the Ravager, Citadel Station and Peragus need KOTOR 2. These commands save two pictures of a ship each and end.

```
kjk play --stage ship:leviathan --headless --cmds "camera 107.5 -372.8 201.3 140 -20 60; wait 3s; screenshot leviathan; camera -666.3 -380.2 166.0 40 -16 60; wait 1s; screenshot leviathan_rear; quit"
kjk play --stage ship:harbinger --headless --cmds "camera 67.7 -194.0 95.7 140 -20 60; wait 3s; screenshot harbinger; camera -335.3 -197.8 77.3 40 -16 60; wait 1s; screenshot harbinger_rear; quit"
kjk play --stage ship:ravager --headless --cmds "camera 198.3 -779.9 390.3 140 -20 60; wait 3s; screenshot ravager; camera -1376.2 -794.9 318.5 40 -16 60; wait 1s; screenshot ravager_rear; quit"
kjk play --stage ship:yavin_station --headless --cmds "camera 114.7 -250.1 72.0 140 -20 60; wait 3s; screenshot yavin_station; camera -242.8 -253.5 55.7 40 -16 60; wait 1s; screenshot yavin_station_rear; quit"
kjk play --stage ship:star_forge --headless --cmds "camera 944.6 -1521.4 624.0 140 -20 60; wait 3s; screenshot star_forge; camera -1707.7 -1546.6 503.0 40 -16 60; wait 1s; screenshot star_forge_rear; quit"
kjk play --stage ship:peragus_mine --headless --cmds "camera 142.5 -363.3 129.7 140 -20 60; wait 3s; screenshot peragus_mine; camera -454.3 -369.0 102.5 40 -16 60; wait 1s; screenshot peragus_mine_rear; quit"
kjk play --stage ship:citadel_station --headless --cmds "camera 482.7 -1121.7 458.6 140 -20 60; wait 3s; screenshot citadel_station; camera -1313.1 -1138.8 376.7 40 -16 60; wait 1s; screenshot citadel_station_rear; quit"
kjk play --stage ship:frigate --headless --cmds "camera 47.8 -115.4 63.6 140 -20 60; wait 3s; screenshot frigate; camera -199.6 -117.8 52.3 40 -16 60; wait 1s; screenshot frigate_rear; quit"
kjk play --stage ship:courier --headless --cmds "camera 15.4 -17.7 8.3 140 -20 60; wait 3s; screenshot courier; camera -15.7 -18.0 6.9 40 -16 60; wait 1s; screenshot courier_rear; quit"
```

### The shape of a large ship

A few boxes are enough for a speeder. A station with a hangar needs its real shape,
or no ship can fly into it. `kjk bake collision` makes that shape from the model:

```
kjk bake collision station.mdl --out my_mod/collision/station.kjkcol
```

The record then names the file. `my_mod` is the ID of the mod.

```toml
[fields]
collision = ["my_mod:collision/station"]
```

- The model can be an `.mdl` file with its `.mdx` beside it, or a `.glb` file that
  `kjk export-model` wrote. With `--game k1` or `--game tsl` it is the name of a model
  of that game.
- Give the command the same numbers as the record when the record moves or turns the
  model. `--at` takes the numbers of `model_at`, and `--turn` takes those of
  `model_turn_deg`.
- The shape is made of small boxes. `--error` says how far they may stand out from the
  model in metres. Without it the command takes the smallest error that makes a file
  of 2 MB or less. Flat sides along the axes of the ship need few boxes, and slanted
  sides need many.
- Bake the file again after every change of the model. The game does not notice a
  file that is out of date.

A ship that flies does not stop at the walls that keep a character on the ground of an
area. A ground vehicle stops there.

Shots and other vehicles meet the baked shape in place of the boxes in `hull`. The
record still needs `hull`. A character on foot runs into those boxes, and the ship's
own movement uses them when it flies into something. A server does not need the model,
because it reads only the baked file.

### The room inside of a ship

A player can stand up from a seat while the ship flies, when the record describes the room
inside of the ship. The game then makes this room by itself. Without the field `inside`
nobody can stand up in open space, unless the server has made an inside for the ship.

The places in the room count from the middle of the ship like all other places of the record. The
exits of the seats, the doorways of the dock ports and the spots for repairs therefore have to be
inside of the room and on its floor. All walls are parallel to the sides of the ship.

```toml
[fields.inside.rooms.cockpit]
from = [4.0, -2.0, -1.0]
to = [8.0, 2.0, 1.4]
walls = [0.55, 0.6, 0.66]
[fields.inside.rooms.hold]
from = [-6.0, -3.0, -1.0]
to = [3.7, 3.0, 1.6]
floor = [0.3, 0.3, 0.32]

[fields.inside]
# The doorway from the hold to the cockpit goes through the walls of both.
doorways = [{ from = [3.6, -0.7, -1.0], to = [4.1, 0.7, 1.1] }]
windows = [{ from = [8.05, -1.6, -0.1], to = [8.1, 1.6, 1.0] }]
furniture = [
    { kind = "kjk.vehicles:furniture/chair", at = [6.0, 0.0, -1.0] },
    { kind = "kjk.vehicles:furniture/console", at = [7.2, 0.0, -1.0], facing_deg = 180.0 },
    { kind = "kjk.vehicles:furniture/lamp", at = [0.0, 0.0, 1.6] },
]
```

An inside needs at least one of `rooms`, `walls` and `area`. A room and every box need `from` and
`to`. Stairs need `up_deg` as well. A piece of furniture needs `kind` and `at`.

| Field | Meaning |
|---|---|
| `rooms` | The rooms, each with a name. The game puts a floor, a ceiling and four walls around each room. |
| `rooms.<name>.from`, `to` | The corner of the room with the smallest numbers, and the corner with the largest numbers. |
| `rooms.<name>.wall_m` | How thick the walls, the floor and the ceiling are, from 0.05 to 2 m. It is 0.15 m without this field. |
| `rooms.<name>.walls`, `floor`, `ceiling` | The colours: how much red, green and blue light they reflect, each from 0 to 1. The walls are light grey without this field. The floor and the ceiling have the colour of the walls when they have none of their own. |
| `doorways` | Boxes that are cut out of the walls, the floors and the ceilings. Each doorway gets a frame. The walls of the two rooms have to touch each other there. Otherwise there is a gap in the floor between them, and nobody finds a way through the doorway. |
| `stairs` | Stairs in the box from `from` to `to`. `up_deg` is the direction in which they go up: 0 to the front of the ship, 90 to its left side, 180 to its rear and 270 to its right side. The last step is as high as the box. `color` is the colour of the steps, which are grey without it. |
| `windows` | The windows. Players see space through them, and nobody gets through them. They have shutters, which the game closes while the ship is on the ground. Each ship has its own shutters. The windows of a docked ship look the same to somebody in front of its port as to its crew. |
| `walls` | More boxes, such as a wall inside of a room. A box can have a `color`. A record without `rooms` can also make its whole room from such boxes. |
| `furniture` | What stands in the rooms. `kind` is the record of the piece and `at` is the middle of its foot. `facing_deg` is 0, 90, 180 or 270, and it is 0 when it is missing. `size` and `color` change the piece. |
| `gravity` | How strong the gravity inside is, from 0.1 to 3. 1 is the gravity of the KOTOR games, and the field has this value when it is missing. |
| `wheel_m` | The room is a wheel that turns about the X axis of the ship. `gravity` is the strength at this distance from the axis, in metres. It can be from 1 to 500. |
| `feels_flight` | With `true` the people inside feel how the ship flies. The field is `false` when it is missing. |

The walls, the windows, the stairs and the solid boxes of the furniture can be 2,048 boxes together.
The furniture can have 8,192 shapes. A ship can have 128 rooms, and 512 doorways and windows
together. No box can be more than 500 m away from the middle of the ship. Let the floor go on for about 1.3 m behind a dock port and behind
the door to a ramp, and put a wall there. A character then has room to walk through the doorway while
the ship is docked, and it cannot fall out of the ship at other times.

The courier, the freighter, the frigate and the station of kjk have rooms with furniture. The courier
has a cabin with an airlock. The freighter has a cockpit, a hold, quarters for the crew, a sick bay,
engineering, an engine room and an airlock. The frigate has three floors. They have a bridge, cabins,
a mess, a sick bay, an armoury, a training room, gun rooms, a cargo room, engineering, a drive room
and an engine hall. The station has a hall, a workshop, a cantina, a store, a control room and two
airlocks. The escape pods and the boarding pod have no rooms, because nobody can stand in them.

`kjk play --stage rooms:freighter` shows the rooms of a ship without a flight. The name behind the
colon is the name of a ship of kjk or the ID of a record. `rooms:freighter@90` turns the ship by 90
degrees to its left, so that the star shines through other windows.

#### Sunlight in the rooms

The star shines through the windows into the rooms of a ship. The patches of sunlight move over the
floor, the walls and the furniture when the ship turns. They have soft edges, which become wider with
the distance from the window. The walls and the solid boxes of the furniture throw shadows. The star
does not shine in while the shutters of the windows are closed, as in a jump. A player sees this light in
the room that the character walks through, in the rooms around the camera `cockpit`, and in the rooms of
a docked ship behind a doorway.

Some things are simpler than in reality.

- The sunlight is not thrown back from the floor and the walls.
- Only the brightest star of a system shines into the rooms.
- A piece of furniture throws the shadow of its solid boxes, not that of its shapes.
- The people in the seats are lit without a test for the windows when the player looks through the
  camera `cockpit`.
- At most 16 windows let in light at once. When more windows face the star, the game takes those that
  let in the most.

#### Furniture

A piece of furniture is a record of the kind `furniture`. X is where the piece looks, Y is its left
side and Z is up. The middle of its foot is at `[0, 0, 0]`. A piece for a wall has the wall behind it
at x = 0.

Every piece needs `size`, `color` and `shapes`. Every shape needs `from` and `to`.

| Field | Meaning |
|---|---|
| `size` | How long, wide and high the piece is, in metres. |
| `color` | The main colour of the piece: red, green and blue, each from 0 to 1. |
| `light` | How bright the glowing shapes of the piece light the room. A lamp under a ceiling has 1. It is 0 when it is missing. |
| `solids` | The boxes that nobody gets through, each with `from` and `to`. Without them the piece stops nobody. |
| `shapes` | What is drawn. Each shape has a box from `from` to `to`. `kind` is `box`, `cylinder` or `ring`, and it is `box` when it is missing. `along` is the direction of a cylinder or a ring: `x`, `y` or `z`. It is `z` when it is missing. `pitch_deg` leans the shape to the front by so many degrees. `color` is the colour of the shape, and without it the shape has the colour of the piece. With `glows = true` the shape glows. |

kjk has these pieces, all under `kjk.vehicles:furniture/`: `chair`, `console`, `screen`, `bunk`,
`holotable`, `table`, `bench`, `locker`, `crate`, `barrel`, `shelf`, `column`, `pipes`, `machine`,
`reactor`, `engine`, `lamp`, `medical_bed`, `pod_hatch`, `airlock_hatch` and `ladder`.

Leave at least 1.2 m between two pieces of furniture, or between a piece and a wall, where people
walk through. A character is 0.76 m wide. In a narrower gap near a doorway, a character that walks
fast can get stuck at the edge of the doorway.

The game works out the light of the lamps once when it loads the room. The light of the lamps falls
on the walls and the furniture, and they throw shadows.

Whoever walks about in the room sees the people who sit in the seats of the ship, with the
animations of their seats. These people can only be looked at. They cannot be spoken to or
attacked until they stand up. The people in the seats see who walks about in the room with the
camera `cockpit`, but not with the other cameras.

`kjk mod check` and the vehicle editor of kjk Studio warn about a place that is not in the
rooms. They look at the exits of each seat, at the doorways of dock ports, ramps and places for
boarders, and at the places for repairs and for getting into an escape pod. A character needs
a floor there, 50 cm of free width and a height of 1.7 m. Walls, windows and furniture can be in
the way. A seat needs one good exit. It does not matter what is between the seat and this exit, such
as the back of the chair or the floor under a turret. The
template `ship` of `kjk mod new` has a shuttle with a small room to start from.

The room exists while a player is aboard and the ship is in open space, and it stays after
the ship has landed. A ship that stands on the ground or beside a pad and has not flown yet has no
room. A player who leaves the seat there gets out beside the ship. All of these rooms together can
use only a share of the cells that a game runs at once. The rule `space.insides.most_share` sets this
share. When all players have gone away from a ship that stands on the ground, the game stores its
room. The ramp comes down again when a player on foot is near the ship. The rule
`space.insides.ramp_near_m` says how near. When an area or a group of ships in space needs a cell,
the game stores a room that nobody is in. The room comes back later. A player
whose ship has no room at the moment stays in the seat.

In such a room and in open space, only a limited number of characters act in every tick of the game.
The rule `space.cells.most_lively` sets this number. These are the characters of the players and
those nearest to them. The others act only once in several ticks, and then they do as much as in all
of these ticks. The rule `space.cells.slow_every` says how many ticks these are. The limit counts for
each room and each part of space alone, because each of them is stepped on a thread of its own. An
area on the ground has no such limit.

#### Gravity inside of a ship

People inside of a ship notice nothing of its flight, unless the record has `feels_flight = true`.
Then three things pull at them:

- When the ship speeds up, slows down or changes its direction, they are pushed the other way.
- When the ship turns, they are pushed away from the axis about which it turns.
- When they walk or jump while the ship turns, they are pushed to the side (the Coriolis force).

The rule `space.insides.most_push_m_s2` says how hard all three together can push at most. Friction
keeps a character that stands on the floor in its place until the push along the floor is too strong.
This limit is the product of the rules `movement.ground.friction` and `movement.ground.stop_speed`. A
stronger push moves the character. A character that jumps is moved by every push. A
push upwards that is stronger than the gravity lifts a character off the floor.

In a wheel the floor is on the inside of the rim, below the axis. People stand with their feet
along the negative Z axis of the ship, as in every room, so the floor should only be a small part
of the rim. The gravity gets weaker nearer to the axis. With `feels_flight = true` people in the
wheel also feel that it turns. Who runs along the rim in the direction of the turn gets heavier,
and who runs against it gets lighter. The rim turns as fast as `gravity` and `wheel_m` need, and
the ship does not have to turn for this.

An area as the inside of a ship can have `gravity` and `feels_flight` too. They stand in
`[fields.inside]`, beside `area`. Only a room can be a wheel.

These forces work on characters that move by the keys of a player, that stand, that jump or
that lie on the floor. They do not work on a character that a script or its own mind walks along
a path, on objects, on shots, or on vehicles inside of the ship. A change of the ship's rate of
turn alone is not felt either.

#### Hits that people inside feel

When a hit damages the hull of a ship, the view of everybody inside of it shakes for a third of a
second. This is the same for a player who walks about in the room and for one who sits in a seat.
It also happens in every other vehicle that has a hull. A hit that takes a tenth of the whole hull or
more shakes the view the most, and a weak hit shakes it a quarter as much. A hit that a shield
absorbs shakes nothing. The option "Combat camera shake" turns this
off. The check is the group `hull shake` of `kjk sim probes`.

### An area as the inside of a ship

The inside of a ship can also be an area of the game. The Ebon Hawk of KOTOR has the area
`ebo_m12aa`, for example.

```toml
[fields.inside.area]
module = "ebo_m12aa"
at = [52.5, 65.3, 2.8]
facing_deg = 90.0

[fields.inside.area.doors]
ramp = { at = [67.0, 47.9, 1.95], facing_deg = -90.0 }
```

Only `module` is required.

| Field | Meaning |
|---|---|
| `module` | The area, by the name of its module. |
| `more` | A list with the other areas of the same ship. The doors of the game lead there. |
| `at` | Where the middle of the ship is in the area `module`, in metres. It is `[0, 0, 0]` when it is missing. |
| `facing_deg` | Where the front of the ship points in the area. 0 is along the X axis of the area, and 90 is along its Y axis. It is 0 when it is missing. |
| `doors` | Where people come in, for each hardpoint of the kinds `dock`, `breach` and `ramp`. The name of an entry is the name of the hardpoint. |

A door has these fields. It needs either `tag` or `at`. A hardpoint without an entry leads to the
place where the area `module` begins.

| Field | Meaning |
|---|---|
| `tag` | The tag of a door or a waypoint in the area. People come in where they do in the game. |
| `at`, `facing_deg` | A place on the floor in metres of the area, and the direction in which people come in there. |
| `module` | The area with the door, when it is one of those in `more`. A ramp cannot lead there. |

The way back begins behind the place of the door and is 1.5 m deep. The floor has to go on there.

The places of the record count from the middle of the ship as always, and `at` and `facing_deg`
say where this is in the area. The areas of the games are often larger than the hull of the ship.
The Ebon Hawk's area is almost twice as large, for example. So only one spot can be at the same
place in both, and the cockpit is a good choice. The fields `exits`, `repair_at` and `enter_at`
then have the places that the area has, even if they are outside of the hull. A character who
leaves the ship on the ground without going through the area comes out beside the hull.

These rules apply to such a ship.

- The area has its own walls, windows and furniture. So `inside` cannot have the fields `rooms`,
  `doorways`, `stairs`, `walls`, `windows` and `furniture` beside `area`. A mod that gives an area
  to a ship with rooms takes the rooms away with `rooms = { clear = true }`, and each of the other
  fields with an empty list.
- The area opens only in a campaign with flights ([`STAR-SYSTEMS.md`](STAR-SYSTEMS.md), "Flights in
  a campaign"). Everywhere else the players stay in their seats.
- The game loads the area when a player is aboard. On the ground a player beside the ship is
  enough. Until the area runs, nobody can stand up.
- A game has each area only once, so only one ship at a time has it. A second ship with the same
  area has no inside until the first ship is gone.
- On a server the ship takes its areas along to a star system that another process runs. It stays when
  the other process does not have these areas, or when another ship has them there already. The
  players on board then read why ([`SERVER.md`](SERVER.md), "Limits").
- The doors, the people and the scripts of the area work as they do in the game. A script or a
  door that leads out of the area still leads to the place that the game wrote there.
- The game draws the ships and the shots outside of the windows only while the ship is in open
  space. The area keeps its own sky otherwise.

### Fields of a seat

Every seat needs `kind` and `at`. A field that is `true` or `false` is `false` when it is missing.

| Field | Meaning |
|---|---|
| `order` | The place of the seat in lists. The seat with the smallest number is the first one. It is 0 when it is missing. Seats with the same number are in the order of their names. |
| `name` | The name of the seat that the player reads on the vehicle screen. Without it the player reads the seat's name in the record. |
| `kind` | `pilot`, `copilot`, `gunner`, `engineer`, `operator`, `passenger` or `rider`. |
| `at`, `facing_deg` | Where the character sits, and which way the character looks. `facing_deg` counts in degrees to the left of the front, and it is 0 when it is missing. |
| `remote_m` | Only for an `operator`. It is more than 0. How far away from the vehicle the character can be, in metres. See "Steering from a distance". |
| `pose` | The animation in the seat. It is the name of a row of `animations.2da`, or the id of an animation that a mod adds, such as `my_mod:anim/sit` (`docs/modding-sdk/animations.md`). The animation should be a loop. `animloop01` sits as on a chair, and so does a character whose model lacks the animation or whose seat names none. `docs/modding-sdk/animations.md` lists the animations that kjk has for this. `kjk mod check` names an animation of a mod that does not exist. When the game is installed, it also warns about a name that is no row of `animations.2da`. |
| `enter`, `enter_ms` | The animation of entering the seat, by the same names as in `pose`, and how long it takes in milliseconds. `enter` needs `enter_ms`. See "Entering and leaving". |
| `leave`, `leave_ms` | The animation of leaving the seat and how long it takes in milliseconds. `leave` needs `leave_ms`. |
| `ik` | Where the hands and the feet are. See "Hands and feet". |
| `exits` | Where a character can stand after leaving. The first place that is not blocked is used. |
| `open` | With `true`, the character sits in the open. Bolts, shots and characters outside of the vehicle can hit the character there, and the character can use a pistol. Without this field the seat is closed. See "Pistols from open seats". |
| `channels` | What the seat controls. A seat with `flight` steers. A seat with `weapon.0` fires the guns of group 0. The first weapon channel is on the attack key and the second one is on the alternate attack key. A seat with `turret` turns the turrets of its groups, and at least one hardpoint of these groups needs an `arc`. A seat with `power` shares the power, and a seat with `systems` can use the special part and the countermeasures. The character who steers can do both when nobody sits in such a seat. A seat with `helm` gives orders to the ship, and so does one with `flight`. A character in a seat with `repair` repairs the part that is damaged the most. A name such as `my_mod:sensors` is a channel of a mod. The keys of that mod that belong to the channel work in the seat ([`MODS.md`](MODS.md), section "Keys for a seat in a vehicle"). |
| `camera` | Where the camera is. It is `chase`, `chase_low`, `turret`, `cockpit`, `orbit` or `rail`. See "The cameras of a seat". |
| `camera_at` | Where the camera `cockpit` is, in metres from the middle of the vehicle. In a pod the player looks through the port from there. Without this field it is 0.25 m in front of `at` and 0.75 m above it, where the eyes of a sitting character are. |
| `crew` | The record of the kind `gunner` for the member of the crew who fires the turrets of the seat while nobody sits there. A companion in the seat fires like this gunner too. Without this field the turrets of an empty seat do not fire, unless the seat has `crew_skill`. The seat needs a weapon channel, and it cannot have `flight`. A mod or a script can choose another gunner for one vehicle (`set_craft_gunner`, `SetVehicleGunner`). |
| `crew_skill` | A member of the ship's own crew without a body works in the seat while nobody sits there. The number is the skill of this crew member: the points of Repair of an engineer, and the points of Awareness of a gunner. The seat needs the channel `repair`, or a weapon channel without `flight`. This crew member repairs nothing while the vehicle is out of action. A mod or a script can change it for one vehicle (`set_crew_skill`, `SetCrewSkill`). |
| `faction`, `rank` | Only members of this faction can sit down in the seat. `faction` is the id of a record of the kind `faction`. `rank` is the name of the lowest rank that can sit there. Without `rank` every member can. `rank` needs `faction`. A mod or a script can put any character into the seat (`seat_character`, `EnterVehicleSeat`). |
| `locked` | With `true`, nobody can enter the seat until a mod or a script unlocks it. See "Locked seats and checks". |
| `check` | The name of a script that decides whether a character can enter the seat. See "Locked seats and checks". |

The first seat in the order that has `flight` and somebody in it steers the
vehicle. A copilot with `flight` thus takes over when the pilot leaves.

### Steering from a distance

A seat with the kind `operator` and the field `remote_m` is for somebody who does not get in. The
character stays where it stands, and the camera goes to the vehicle. The droid `scout_droid` of kjk
has such a seat for a distance of at most 80 m.

- A character can take the seat from anywhere within `remote_m` of the vehicle. A player presses
  the use key beside the vehicle, or enters the console command `seat operator`. A script uses
  `ActionEnterSeat`, and a mod uses `seat_character`.
- The use key ends it. It also ends when the vehicle is farther away than `remote_m`, when the
  vehicle is out of action, and when the character is knocked out. In the first two of these cases
  the player reads that the vehicle is out of reach.
- The character cannot walk or fight in the meantime. Enemies see it where it stands and can hit it
  there.
- When the vehicle goes to another area or to another part of space, the character stays behind.
- Nobody can send the vehicle on a journey from this seat, or change its parts.
- The seat has no `enter_ms`, no `leave_ms` and no `open`.
- A vehicle with an `inside` cannot have such a seat. The game refuses its record and names the field.

The droid that KOTOR 2 lets the player steer in some scenes has nothing to do with this. It works
as in the game.

This command steers the droid away from the player and saves two pictures. The second one shows
what the droid sees.

```
kjk play --headless --cmds "warp danm14aa; wait 5s; vehicle scout_droid; wait 1s; seat operator; wait 1s; screenshot droid; seat camera cockpit; wait 1s; screenshot droid_view; quit"
```

### Guns that stand on the ground

A vehicle without `tuning` never moves. With a seat of the kind `gunner` and one hardpoint for a
gun it is a gun emplacement. `gun_emplacement` of kjk is one. It has a twin laser turret, and its
gunner sits in the open. Nobody fires it while the seat is empty. An enemy on foot who is close to
it gets into the seat when hostile ships come (see "What people on foot do about vehicles").

```
kjk play --headless --cmds "warp danm14aa; wait 5s; vehicle gun_emplacement; wait 1s; seat gunner; wait 1s; screenshot emplacement; quit"
```

### Locked seats and checks

Nobody can enter a locked seat. A script locks and unlocks a seat of one vehicle with
`SetVehicleSeatLocked`, and a mod does it with `lock_craft_seat` or `lock_seat`. A saved game keeps
that. Whoever sits in the seat when it is locked stays there, and can leave. The vehicle screen
marks a locked seat.

A `check` is a script of the game. It runs when a character wants to sit down in the seat.
`OBJECT_SELF` is the vehicle and `GetEnteringObject()` is the character. The script has the form
`int StartingConditional()`. The character sits down in the same tick when the result is not 0.
Otherwise the character does not sit down, and the player reads that this is not possible. When the
area does not have the script, nobody gets in.

```c
int StartingConditional()
{
    // Only somebody with the keycard can fly the shuttle.
    return GetIsObjectValid(GetItemPossessedBy(GetEnteringObject(), "shuttle_key"));
}
```

These are the rules for a check.

- The script is asked for every character who sits down. This is also so for one who changes from
  another seat of the vehicle, and for a companion whom the player sends to the seat.
- The script is asked for a character with the action `ActionEnterSeat` when the character arrives
  at the seat.
- The script runs in the area where the character is. For somebody in the rooms of a ship this is
  the inside of the ship. For somebody who wants to get into a pod at a port of a station it can be
  the area behind the port.
- Creatures who look for a free seat on their own leave out a seat with a check. So do the crews of
  encounters, and everybody who asks for the first free seat.
- `EnterVehicleSeat`, `seat_character` and `seat` put a character into the seat without asking the
  script. They cannot put anybody into a locked seat.

### Entering and leaving

A character goes from the ground to the seat in `enter_ms` milliseconds, and it plays the animation
`enter` on the way. The seat controls nothing until the character sits. Leaving takes `leave_ms`
milliseconds. The character then stands at one of the `exits`. It can enter and leave at once when
the record has none of these fields.

When none of the `exits` is free, the game tries the left side of the vehicle, the right side and
the rear. It looks at the height of the ground there first, and then at the height of the floor
under the seat. A ship can thus float beside a platform that is higher than the lowest part of its
hull. The last place is the top of the vehicle. In space a character gets out only where it has
something to stand on. When no place is free, the character stays in the seat.

- A character that changes from one seat to another does not play an animation.
- A character leaves a fast vehicle at once. The rule `vehicles.seats.jump_off_m_s` says from which
  speed on.
- A companion that is still on its way into the vehicle leaves at once when the player leaves.
- A script or a mod that takes a character out of a vehicle does so at once.
- A character that walks through a dock port plays no animation of a seat.
- A character that is knocked out or dead falls out of the vehicle, or into the room of a ship. In
  open space, a character in a vehicle without a room stays in the seat. The vehicle gets no commands
  from this seat until the character gets up. Until then the character also gives no orders to the
  squad, begins no journey, buys no parts, turns and fires no guns and repairs nothing. A knocked out
  character of somebody else in the seat of the pilot does not keep an AI pilot flying either.

The speeder bike of kjk has all of these fields. Its driver needs 0.9 s to get on and 0.8 s to get
off.

### Hands and feet

The field `ik` of a seat says where the hands and the feet of the character are. The game bends the
arms and the legs so that they reach these places. They stay there while the animation of the seat
moves the body, and on every body shape.

```toml
[fields.seats.pilot.ik]
hands = ["handle_left", "handle_right"]
hands_at = [[0.0, 0.05, 0.0], [0.0, -0.05, 0.0]]
feet_at = [[-1.2, 0.3, -0.3], [-1.2, -0.3, -0.3]]
```

| Field | Meaning |
|---|---|
| `hands`, `feet` | The names of nodes in the model of the vehicle. The hands and feet go along when such a node moves, as handles do that turn with the wheel. |
| `hands_at`, `feet_at` | Places in metres. They count from the nodes when the record names nodes, and from the middle of the vehicle when it does not. The hands are held at the palms, and the feet at the soles. |

All four fields can be missing. Each list has at most two entries, the left side first and then the
right side. The left is the left of the character. A
place that an arm or a leg cannot reach is as far away as it goes.

### The cameras of a seat

| Camera | Where it is |
|---|---|
| `chase` | Behind the vehicle and above it. |
| `chase_low` | Behind the vehicle, 30% closer and lower than `chase`. |
| `turret` | Behind the first turret of the seat, on the outside of the hull. |
| `cockpit` | At the eyes of the character, inside of the vehicle. The top of the picture leans with the vehicle. |
| `orbit` | Around the vehicle, 1.6 times as far away as `chase`. The mouse wheel brings it closer or moves it away. |
| `rail` | On the path of the vehicle, behind it. It looks ahead along the path. When the vehicle goes to the side of its path, the camera stays on the path. |

- A seat with a turret has the camera `turret` when the record does not name one. Every other seat
  has `chase`.
- A vehicle whose record has a room (`inside`) shows this room around the camera `cockpit`. Its hull
  and its parts are hidden for this player while the camera is there. Other vehicles show their
  model. The head of the player's own character is hidden. The people who walk about in the room are
  drawn too. They can only be looked at, and what they say is not heard.
- A ship whose inside is an area of a game shows no area around the camera `cockpit`. It shows its own
  model there, and the people in the area are not drawn.
- A player who uses first person gets the camera `cockpit` in every seat except one with the camera
  `orbit` or `rail`.
- With `orbit` and `rail` the view does not steer. The keys for left and right turn a vehicle on
  the ground. A ship can only be turned with a joystick or by an order.
- A vehicle without a path has the camera `rail` at a fixed place behind it.
- A mod can move the camera further (`docs/modding-sdk/tier3-spec.md`).
- The camera of a character on foot stops in front of the hull of a ship that stands still, as it
  does at a wall. This is so in every combat mode, and also with the camera of a mod.

The console command `seat` shows the cameras without a change to the record. `seat pilot` gets the
player's character into the seat with the name `pilot`, and `seat 2` into the second one.
`seat camera cockpit` gives the player this camera in every seat, and `seat camera off` ends that.
Three numbers can follow `orbit`. With `seat camera orbit 90 10 1` the camera is 90 degrees to the
left of the nose and 10 degrees above the vehicle, at the usual distance.

This command flies the courier into space, puts a soldier into its cabin and saves a picture of the
soldier from the seat of the pilot. The game pauses when the soldier comes into sight. The pilot can
only sit down after that pause, so the command ends it with the space bar. The order `helm course`
lets the pilot look to the side while the ship keeps its course.

```
kjk play --stage space --headless --cmds "wait world; seat pilot; wait 1s; voyage launch; wait 20s; seat leave; wait 3s; god; spawn g_sithtroop01; await /rtwp/paused == true 20s; ui keys tap Space; await /rtwp/paused == false 20s; seat pilot; wait 2s; seat camera cockpit; wait 1s; helm course; wait 500ms; ui look to 180 0; wait 1s; screenshot people_in_the_room; quit"
```

### Fields of a wheel

Every wheel needs `at` and `radius_m`.

| Field | Meaning |
|---|---|
| `at` | Where the middle of the wheel is while the vehicle stands on level ground. |
| `radius_m`, `width_m` | Half the height of the wheel, and how wide it is, in metres. `width_m` is 0.3 when it is missing. |
| `steers` | Whether the wheel turns to the side with the steering. It only changes what the player sees. It is `false` when it is missing. |
| `drives` | Whether the engine turns the wheel. A vehicle speeds up and brakes only with such wheels, and only while they touch the ground. It is `true` when it is missing. |
| `node` | The part of the vehicle's model that is the wheel. The game turns it and moves it up and down. A vehicle without a model gets plain wheels. |

A vehicle has at most 16 wheels. At least one of them has to have `drives = true`.

### Hardpoints, guns and shots

A hardpoint is a place for a part. Its name cannot have a `/`. Every hardpoint needs `kinds`. These
are its fields.

| Field | Meaning |
|---|---|
| `order` | The place of the hardpoint in lists. It is 0 when it is missing. |
| `name` | The name of the place that the player reads on the vehicle screen. Without it the player reads the hardpoint's name in the record. |
| `kinds` | What fits here, such as `weapon`, `dock`, `breach`, `ramp` or `pod`. |
| `size` | The largest part that fits, from 1 to 5. It is 1 when it is missing. |
| `at`, `turn_deg` | Where the hardpoint is, and which way it looks: yaw, pitch and roll in degrees. All of these numbers are 0 when they are missing. |
| `half` | Half the size of the part's box. A shot that hits this box damages the part. Without this field no shot can hit the part. For a dock port and a ramp it is half the depth, the width and the height of the doorway, and it is `[0.5, 0.8, 1.25]` when it is missing. |
| `door_at` | Only for a ramp. The middle of the doorway inside of the ship that leads to the ramp. |
| `faction`, `rank` | Only for a dock port. Only a ship with a member of this faction in one of its seats can dock here. `rank` is the name of the lowest rank that is enough, and it needs `faction`. Every ship can dock at a vehicle that is out of action. |
| `breaches` | Only for a dock port. Whether it also docks at the `breach` hardpoints of other ships. It is `false` when it is missing. |
| `shut_by` | Only for a dock port and a `breach`. The component of a mod that shuts the port, such as `my_mod:hatch`. See "Dock ports". |
| `enter_at` | Only for an escape pod. Where a character inside of the ship stands to get into it. |
| `group` | The group of guns that fire together. It is 0 when the record does not say. |
| `arc` | How far a turret here can turn. See "Turrets". |
| `repair_at` | Where a character stands to repair the part. Without this field only an engineer and a station can repair it. |
| `required` | Whether the vehicle must have a part here. A vehicle with `disabled_by = "parts"` is out of action when it has lost all of these parts. It is `false` when it is missing. |
| `socket` | The node of the vehicle's model at which the part is drawn. Without it, or when the model has no such node, the part is drawn at `at`. |

A vehicle can have 64 seats and 128 hardpoints. At most 2 of the hardpoints can be ramps.

A gun is a part of the kind `weapon` with the field `gun`. The gun says which shot it fires (`shot`)
and how long it takes from one shot to the next in milliseconds (`interval_ms`). It needs both
fields. The field `points` of the part says how much damage the part takes. A worn gun fires more
slowly. The rule `vehicles.guns.worn_at` says from which loss of points on, and the rule
`vehicles.guns.worn_delay` says how slow the gun gets at most. A gun without any points left does not
fire.

A gun can also have `spread_deg`. Each shot then strays from the direction of the gun by chance, by at
most so many degrees. The spread gets smaller or larger in this order.

1. The parts of the vehicle with `spread_mul` in their `tuning_deltas`. A worn part does only a share
   of it.
2. The changes of mods (`change_craft_stat` with `spread`) and of crafted parts.
3. The skill of a companion or of a crew member without a body who fires the gun. Each point of
   Dexterity modifier and Awareness makes the spread smaller. The rules `vehicles.crew.aim_per_point`
   and `vehicles.crew.aim_most` set how much one point and all points together take away.

A guided missile never strays. The guns of kjk have no spread, and their gunners aim past the target
by a little instead. A player who fires a gun with a spread sees the own shots at once, because the
game of the player finds the same directions as the host.

A record of the kind `shot` describes what a gun fires. It needs `speed_m_s`, `life_ms` and
`damage`.

| Field of a `shot` | Meaning |
|---|---|
| `speed_m_s` | How fast the shot is, in metres per second. The speed of the vehicle that fires comes on top of this. |
| `life_ms` | How long the shot flies, in milliseconds. |
| `damage` | How many points of damage the shot does. |
| `damage_type` | The ID of a record of the kind `damage_type`. Without this field everything that the shot hits takes the same damage. |
| `guidance` | The ID of a record of the kind `guidance`. A shot with this field is a guided missile. See "Guided missiles". |
| `radius_m` | How thick the shot is for what it hits: half of its width in metres. It is 0.05 when it is missing. |
| `color` | The colour of its light: red, green and blue, each from 0 to 1. It is `[1.0, 0.25, 0.1]` when it is missing, which is a red. |
| `length_m`, `width_m` | How long and how wide the shot is drawn, in metres. They are 3 and 0.12 when they are missing. |
| `sound`, `hit_sound` | The sound of the gun, and the sound where the shot hits. Both are names of sound files of the game, without the ending. |

A record of the kind `damage_type` says how much of the damage of a shot something takes, in
thousandths. 1,000 means all of it, and every number is 1,000 when it is missing. Only `name` is
required.

| Field of a `damage_type` | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `shield_thousandths` | How much of the damage a shield takes. A shot with 0 never gets through a shield. |
| `armour_thousandths` | How much of the damage a vehicle with each class of armour takes. The fields inside are `light`, `medium`, `heavy` and `capital`. A shot with 0 for a class cannot damage the hull or the parts of such a vehicle. |
| `hull_thousandths` | How much of the damage the hull takes. |
| `part_thousandths` | How much of the damage the part takes that is hit. |
| `crew_thousandths` | How much of the damage a character takes. |
| `row` | The row of `damagetypes.2da` that counts for the resistances and the immunities of a character. |

The number for the armour is multiplied with the one for the hull or the part. kjk has the kinds
`energy`, `explosion`, `ion` and `small_arms`. An ion shot does twice its damage to shields and to
parts, 15% of it to the hull, and nothing to a character. The light ion cannon therefore does 200
points of damage in a second to a shield or a part and 15 to the hull. The light laser cannon does 125
to each of them. Missiles do `explosion`, which is the same to everything. `small_arms` is the kind of the blaster bolts that
characters on foot fire at vehicles.

```toml
schema = 1
record = "my_mod:shot/heavy_laser"

[fields]
speed_m_s = 500.0
life_ms = 2000
damage = 60
damage_type = "kjk.vehicles:damage_type/energy"
color = [0.2, 1.0, 0.3]
length_m = 9.0
width_m = 0.25
```

### Turrets

A gun in a hardpoint with the field `arc` is a turret. `yaw_deg` is how far it turns to
the right and to the left, from -180 to 180. `pitch_deg` is how far it turns down and up, from -90 to
90. An `arc` needs both. `turn_deg_s` is how many degrees the turret turns in a second, and it is 90
when it is missing. The degrees count from the direction in which the hardpoint looks.

```toml
[fields.hardpoints.turret_top]
kinds = ["weapon"]
at = [1.5, 0.0, 4.4]
arc = { yaw_deg = [-180.0, 180.0], pitch_deg = [-5.0, 85.0], turn_deg_s = 100.0 }
group = 1
```

The seat with the channels `turret` and `weapon.1` aims and fires this turret. All
turrets of a seat look the same way, and they turn as fast as the slowest of them. A gun
does not fire while the player looks to a place outside of its arc.

A record of the kind `gunner` describes a member of the crew who fires turrets. The
gunner picks the enemy with the most points. No field is required.

| Field of a `gunner` | Meaning | Without the field |
|---|---|---|
| `policy` | What picks the enemy. `threat` counts the points of the fields below. The field can also name a function of a mod, for example `my_mod:weakest`. This function then picks the enemy. | `threat` |
| `near` | The points for an enemy right next to the ship. An enemy that is farther away has fewer points. An enemy at the end of the range has 0. | 1 |
| `attacker` | The points for an enemy that attacks the ship. | 1 |
| `weak` | The points for an enemy with almost no hull left. An enemy without damage has 0. | 0.5 |
| `keep` | The points for the enemy that the gunner fires at already. | 0.3 |
| `aim_error_deg` | How far the gunner aims past the enemy at most, in degrees. | 1 |
| `reaction_ms` | How long the gunner keeps the same mistake, in milliseconds. | 600 |
| `fire_angle_deg` | The gunner fires when the guns point closer to the right direction than this, in degrees. | 3 |
| `range_share` | The gunner fires from this share of the reach of the guns on. | 0.8 |

kjk has two gunners. `kjk.vehicles:gunner/regular` fires the turrets of all ships. A mod or a script
can choose another gunner for a turret of one ship. This can be `kjk.vehicles:gunner/veteran`, who
aims better and fires from farther away, or a gunner of the mod. The mod or the script names the ship,
the seat and the gunner. A saved game keeps the new gunner.

### Parts on parts

A part can have places for other parts. Its field `hardpoints` lists them, each under its own name.
The modular turret of kjk is such a part. It has no gun of its own and places for two small guns.

```toml
schema = 1
record = "my_mod:part/twin_mount"

[fields]
name = "Twin mount"
kind = "weapon"
size = 2

[fields.hardpoints.left]
kinds = ["weapon"]
at = [0.4, 0.45, 0.2]

[fields.hardpoints.right]
kinds = ["weapon"]
at = [0.4, -0.45, 0.2]

[fields.loadout]
left = "kjk.vehicles:part/light_laser_cannon"
right = "kjk.vehicles:part/light_laser_cannon"
```

| Field of a place | Meaning |
|---|---|
| `kinds`, `size` | What fits here, as for a hardpoint of a vehicle. `kinds` is required, and it cannot have `dock`, `breach`, `ramp` and `pod`. A part with places of its own does not fit. |
| `at`, `turn_deg` | Where the place is and which way it looks, seen from the hardpoint of the part below. All guns of a turret point where the turret points, so `turn_deg` counts only on a part that does not turn. |
| `half` | Half the size of the box where a shot damages the part. |
| `order`, `name` | The order in lists, and the name that the player reads. |
| `required` | Whether the part below needs a part here. |

`loadout` names the parts that a new part has in its places. A set of parts for a vehicle names a
part on another part by both places. The set `freighter_gunship` of kjk has an ion cannon on the left
side of the top turret.

```toml
[fields.parts]
turret_top = "kjk.vehicles:part/modular_turret"
"turret_top/left" = "kjk.vehicles:part/light_ion_cannon"
```

These rules apply to a part on another part.

- It belongs to the same group of guns as the hardpoint below, and the same seat fires it.
- On a turret it goes around the turret when the turret turns.
- It does not work while the part below is switched off or destroyed.
- It has a permanent number, points, heat and power of its own, as every part has.
- It has its own line on the vehicle screen, and a workshop can change it there.
- A workshop that removes the part below also takes the parts on it. The player gets the credits for
  all of them.

A part can have 16 places. The records name up to 256 boxes on one vehicle that shots can hit,
counting the places on every part that fits.

### Parts

A part is a record of the kind `part`. Every part needs `name` and `kind`. These are the fields.

| Field | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `kind`, `size` | Where the part fits. A hardpoint takes the kinds in its list `kinds`, up to its `size`. `size` is from 1 to 5, and it is 1 when it is missing. |
| `mass_kg` | The mass of the part in kilograms. It is 0 when it is missing. |
| `price` | How many credits a workshop asks for the part. Without this field the part costs nothing. |
| `points` | How much damage the part takes. It is 100 when it is missing. A part that has lost too many of its points works worse, and a part without any points does not work. The rule `vehicles.guns.worn_at` says how many points these are. |
| `gun` | The gun of a part of the kind `weapon`. See "Hardpoints, guns and shots". |
| `shield` | The shield of a part of the kind `shield`. See "Shields". |
| `power_output` | How much power the part makes, up to 10,000. A part with this field is a reactor. It is 0 when it is missing. |
| `power_draw` | How much power the part needs, up to 10,000. It is 0 when it is missing. |
| `priority` | Which parts stop first when the power is not enough. The part with the smallest number stops first. It is 0 when the record does not say. |
| `heat_per_s` | How hot the part gets in a second of work, as a percentage of what it can take, up to 1,000. A gun works from a shot until it can fire again. A part with `active` works while its effect lasts, an engine while the pilot boosts, and every other part always. It is 0 when it is missing. |
| `tuning_deltas` | How the part changes the numbers of the vehicle. See "The effects of parts". |
| `rolled` | The numbers that each part of this kind changes by chance. See "The effects of parts". |
| `active` | What the part does when its key is pressed. |
| `hook` | The function of a mod that does the work of the part, such as `cloak:stealth`. See "Events, damage and orders for mods". |
| `jump_drive` | A ship with this part can jump to other star systems. The number says how many times as long as usual its jumps take ([`STAR-SYSTEMS.md`](STAR-SYSTEMS.md)). It is from 0.05 to 20. |
| `pod` | The vehicle that an escape pod becomes when it leaves the ship. Every part of the kind `pod` needs this field. |
| `audio` | The sounds of the part, each under the moment at which it plays. See "The sounds of vehicles". |
| `hardpoints`, `loadout` | The places for other parts on this part, and the parts that a new part has there. See "Parts on parts". |
| `model`, `fallback_model` | The model of the part. The second one is drawn when the game does not have the first one. |
| `model_at`, `model_turn_deg`, `model_scale` | Where the model is, seen from the hardpoint, how it is turned, and how many times as large as usual it is. `model_scale` is from 0.01 to 100, and it is 1 when it is missing. |
| `lods` | Simpler models for a camera that is farther away. Each needs a `model` and the distance `from_m` in metres. Each distance is larger than the one before it. |
| `paint` | The red, green and blue that the vehicle is painted in, from 0 to 1. The colours of its model are multiplied by them. When several parts have a paint, the first one counts. A room inside of a ship keeps its colours, and the pieces of a ship that breaks up have its paint. |
| `glow` | The red, green and blue of the light that the part makes. |
| `vfx` | The effects of the part, each under the moment at which it shows. See "The effects of parts". |

Everybody sees the parts of every vehicle. A part without a model is not drawn. In a
vehicle without a model, such a part is drawn as a box too. A broken part is not
drawn.

#### The effects of parts

`vfx` can have these moments.

| Moment | When the effect shows |
|---|---|
| `engine_trail` | While the pilot gives thrust. |
| `boost_trail` | While the vehicle boosts, and while the effect `afterburner_burst` of the part lasts. |
| `active` | While the effect of the part's key lasts. |

The value is the name of an effect model of the game or of a mod. Its particles come out of the
hardpoint to the rear. The value `trail` is a streak of light of kjk in the colour `glow` of the
part. An engine that works harder has a longer streak. The afterburner of kjk has a blue one.

```toml
[fields]
glow = [0.4, 0.65, 1.0]
vfx = { boost_trail = "trail" }
```

kjk has three paints for the hardpoint `paint` of the speeder bike. These are
`kjk.vehicles:part/red_paint`, `kjk.vehicles:part/blue_paint` and `kjk.vehicles:part/black_paint`. A
workshop has them, and a new bike has none. The command `vehicle bike_racer` puts a red bike with an
afterburner in front of the player.

This command saves two pictures of this bike while its afterburner burns. The second picture is from
farther away.

```
kjk play --headless --cmds "warp danm14aa; wait 5s; vehicle bike_racer; wait 1s; seat pilot; wait 2s; seat camera orbit 150 12 1; seat special; wait 1s; screenshot red_bike; seat camera orbit 150 12 6; wait 300ms; screenshot red_bike_far; quit"
```

`tuning_deltas` can have these names. A name that ends in `mul` multiplies the number of
the vehicle, and one with `add` adds to it.

| Name | What it changes |
|---|---|
| `mass_mul` | The mass. |
| `accel_mul`, `accel_add_m_s2` | How fast the vehicle speeds up. |
| `turn_mul`, `turn_add_deg_s` | How fast the vehicle turns. |
| `top_speed_mul`, `top_speed_add_m_s` | The top speed. |
| `boost_speed_mul`, `boost_speed_add_m_s` | The speed with boost. |
| `sensors_mul` | How far the sensors reach. |
| `signature_mul` | How easy it is to find the vehicle. |
| `spread_mul` | How far the shots of the guns stray. |

A vehicle with parts of the kind `engine` needs them. When one of two engines is broken,
the vehicle speeds up half as fast. It also turns more slowly. The rule `vehicles.power.turn_lost`
says how much of its turn rate a vehicle has lost when all of its engines are broken. With one broken
engine of two it has lost half of that. A vehicle without such parts has its engines built in.

A ship whose engines push only on one side turns towards the other side by itself. `at` of the
hardpoints says where each engine is. The rule `vehicles.power.lopsided_pull` says how fast the ship
turns at full thrust. With less thrust it turns more slowly. The pilot can steer against it, and an AI pilot
always does. The handling models `space`, `atmosphere` and `hover` do this. Wheels, tracks, legs
and rails keep a vehicle on its course. A handling model of a mod decides about this by itself.

`rolled` is for crafted parts. Every part of such a kind changes some numbers of the vehicle by
chance, and it keeps them for good. A part gets four of the numbers in the list, or all of them
when the list is shorter. Each entry has the smallest and the largest change in thousandths, from
-1,000 to 9,000. The names are those of `change_craft_stat`: `mass`, `accel`, `brake`, `left_accel`,
`right_accel`, `up_accel`, `down_accel`, `pitch`, `yaw`, `roll`, `top_speed`, `boost_speed`, `shield`,
`shield_recharge`, `sensors`, `signature`, `jump_time`, `thrust`, `turn` and `spread`. With this engine
a ship speeds up 5% to 20% faster, and it may be easier to find:

```toml
[fields.rolled]
accel = [50, 200]
signature = [0, 80]
```

The permanent number of the part decides what it gets, so every player's computer finds the
same and nothing about it has to be sent.

#### How the numbers of a vehicle add up

The host works out what a vehicle can do in this order.

1. The numbers of the handling record.
2. The parts with their `tuning_deltas`, in the order of the hardpoints. A worn part does only a
   share of them.
3. The skill of the pilot. Each point of Dexterity modifier and Awareness makes the vehicle turn
   faster. The rules `vehicles.crew.turn_per_point` and `vehicles.crew.turn_most` set how much one
   point and all points together add.
4. The changes of mods (`change_craft_stat`) and of crafted parts. All of them add up.
5. The mass of the cargo. A script sets it with `set_craft_cargo` or `SetVehicleCargo` and reads it
   with `read_craft_cargo` or `GetVehicleCargo`. A WASM mod does the same with `set_cargo` and
   `cargo`. A vehicle
   that is twice as heavy speeds up and brakes half as fast. A pilot who throws the cargo away
   gets rid of this mass.
6. Broken engines and the power of the engines.
7. The limits of the engine.

The players get only the result (`CraftStats`).

#### Parts with a key

An `active` needs `effect`, `slot`, `duration_ms` and `cooldown_ms`. A part with a `gun` cannot have
an `active`.

| Field of `active` | Meaning |
|---|---|
| `effect` | What happens. `afterburner_burst` makes the vehicle faster. `shield_overcharge` charges the shields faster, also right after a hit. `chaff` leads missiles astray and prevents new locks. `ecm` jams the missiles of the enemies in reach. See "Jammers". `sensor_cloak` hides the vehicle from the sensors of others, except from close by. `tractor_beam` pulls another ship to a dock port. See "Docking by force". `tow_line` takes a wreck, an empty ship or an object in tow. See "Tow lines". `hook` leaves the effect to the function of a mod, which the part names with `hook`. It needs a `cooldown_ms` of at least 100. |
| `slot` | The key: `special`, `countermeasures`, `boost` or `jump`. All parts with the same key start together. |
| `duration_ms`, `cooldown_ms` | How long the effect lasts, and how long the part rests after that, in milliseconds. `duration_ms` is more than 0, and both together are at most 65,535. |
| `heat_cost` | How hot one use makes the part, in percent, from 0 to 100. It is 0 when it is missing. |
| `power_draw` | How much more power the part needs while the effect lasts. It is 0 when it is missing. |
| `reach_m` | Only for `tractor_beam`, `tow_line` and `ecm`, which need it. How far it reaches. A beam counts from the dock port, a line from the hull, and a jammer from the middle of the vehicle. |
| `pull_m_s` | Only for `tractor_beam` and `tow_line`, which need it. How fast it pulls. |
| `length_m` | Only for `tow_line`, which needs it. How many metres of room the line leaves between the two ships. |
| `strength_kn` | Only for `tow_line`, which needs it. The most force that the line can do, in kilonewtons. With 1,000 it speeds up 100 tonnes by 10 m/s in a second. |

How strong each effect is stands in the chapter "Vehicles and Ships" of
[`RULEBOOK.md`](RULEBOOK.md). How likely it is that chaff leads a missile astray is a
field of the missile's `guidance` record, `decoyed_thousandths`. A missile with 0 cannot
be led astray, and with 1,000 it always is.

#### Jammers

A jammer is a part with the effect `ecm`. It protects all ships of its side, and not only its own
ship.

- When the jammer starts, each missile that follows a ship of its side within `reach_m` can lose that
  ship. How likely this is stands in the field `jammed_thousandths` of the missile's `guidance` record.
- While the jammer works, no enemy within `reach_m` can lock a missile. A lock that an enemy has already
  fades, as if the target was no longer in front of the launcher. The enemy reads "An enemy jams your
  missile locks".

The part `kjk.vehicles:part/jammer` reaches 2,000 m, works for 5 seconds and rests for 20 seconds after
that. It fits into the places of a ship for equipment, and the workshops sell it. The frigate of kjk
has one on its hull behind the bridge. An AI pilot starts it with the key for the countermeasures, when
a missile that follows the ship is close.

#### Power and heat

A vehicle with a reactor divides its power by 16 points between the engines, the shields,
the weapons and the systems. At first each of the four has 4 points. A key moves points to one of
them. This one then has as many points as the rule `vehicles.power.favoured_pips` says, and the
other three divide the rest. The same key brings the balance back. More points
also make the engines faster and let the vehicle turn faster, charge the shields faster, let the
guns fire more often and let the sensors reach further.

The kind of a part says which of the four its power comes from.

| Kind of the part | Where its power comes from |
|---|---|
| `engine`, `booster`, `repulsor` | The engines |
| `shield` | The shields |
| `weapon` | The weapons |
| Every other kind | The systems |

What one of the four does not need goes to the others. When the power is still not enough,
parts stop. Each of the four stops its own parts, and the part with the smallest `priority` stops
first. Of two parts with the same
priority the one whose hardpoint comes later stops first. `kjk mod check` warns when the usual
parts of a vehicle need more power than its reactor makes. The page **Parts** of the vehicle screen
warns the player too, for the parts that the vehicle has and for a part that a workshop offers. It
names the parts that stay without power when each of the four has 4 points. The player can still buy
such a part. A vehicle without a reactor has all the power that it needs.

A part with 100% heat stops. It works again when it has cooled down. The rule
`vehicles.heat.cooled_at` says how much heat it can still have then.

#### Sets of parts

The field `loadout` of a vehicle names its usual parts. A record of the kind `loadout` is
another set of parts for the same vehicle. It needs `name` and `vehicle`. A hardpoint that is not in
`parts` stays empty.

```toml
schema = 1
record = "my_mod:loadout/courier_racer"

[fields]
name = "Racer"
vehicle = "kjk.vehicles:vehicle/courier"

[fields.parts]
reactor = "kjk.vehicles:part/small_reactor"
engine_left = "kjk.vehicles:part/ion_engine"
engine_right = "kjk.vehicles:part/ion_engine"
booster = "my_mod:part/racing_booster"
```

`vehicle courier_racer` calls a courier with these parts, and `refit courier_racer` puts
them into the courier that you sit in. A part that stays in its hardpoint keeps its
damage. kjk refuses a set with a part that does not fit, a set without a required part,
and a set that is too heavy. It also refuses parts that use power when the vehicle has a
place for a reactor and the set has none.

`kjk mod new my_ship --template ship` makes a mod with a small ship, a reactor and a
booster of its own, and a second set of parts. The mod also has a shuttle with a room
inside.

### Shields

A shield generator is a part of the kind `shield` with the field `shield`. It needs `points` and
`recharge_per_s`.

| Field of `shield` | Meaning |
|---|---|
| `points` | How much damage the shield takes on each side of the vehicle. It is more than 0. A vehicle with several generators has the sum of their points. |
| `recharge_per_s` | How many points each side gets back in a second. |
| `recharge_after_ms` | How long a side has to be without a hit until it gets points back, in milliseconds. It is 4,000 when it is missing. |
| `color` | The light of the shield where a shot hits it: red, green and blue, each from 0 to 1. It is `[0.3, 0.6, 1.0]` when it is missing, which is a blue. |

The shield of the side that is hit takes the damage first. The rest of a shot that is
too strong for it goes on to the hull. A worn generator charges the shield more slowly, and a broken
one makes no shield. The rule `vehicles.guns.worn_at` says from which loss of points on a part is
worn.

### Sensors

A vehicle with `sensors_m` keeps a list of the ships that it knows. The list has up to
64 ships, and when there are more, it keeps the nearest ones. A planet or a station
between two ships hides them from each other. The sensors know a ship in three ways.

| Level | From where on | What the pilot reads |
|---|---|---|
| Detected | The whole range | "Unknown ship" and the distance |
| Identified | A part of the range (`vehicles.sensors.identify_share`) | The name and the distance |
| Scanned | A smaller part of the range (`vehicles.sensors.scan_share`), after some seconds (`vehicles.sensors.scan_ms`) | The name, the distance and how much of the hull is left |

The numbers are in the chapter "Vehicles and Ships" of [`RULEBOOK.md`](RULEBOOK.md). A
native plugin can replace the rule with `VehicleEngine::sensor_rules`. A mod with a WASM module can
change what the sensors find, for all vehicles or only for some
(`docs/modding-sdk/tier3-spec.md`, section "Decisions about space").

The list exists only on the host. The host sends each player who joined the list of that player's
own ship, up to five times a second. A ship that is in no list of the player's side is not sent, and
the game does not draw it. The section "Ships that the sensors have not found" of
[`docs/SERVER.md`](SERVER.md) says which ships are sent all the same, and how a host switches this off. A
player who plays alone is sent every ship.

### Guided missiles

A missile is a shot whose record names a `guidance` record. The gun that fires it is a
launcher, and it works like any other gun.

Only `turn_deg_s` is required.

| Field of a `guidance` record | Meaning | Without the field |
|---|---|---|
| `pursuit` | How the missile turns. `pure` always points at the target. `lead` points at the place where the two will meet. `proportional` turns faster than the direction to the target turns, and it needs the smallest turns. | `proportional` |
| `gain` | How many times as fast as that direction the missile turns. Only `proportional` uses it. | 4 |
| `turn_deg_s` | How many degrees the missile turns in a second at most. | |
| `seeker_deg` | How far from its nose the missile sees the target, in degrees. When the target is further to the side, the missile loses it for good and flies straight on. | 60 |
| `straight_ms` | How long the missile flies straight on after it left the launcher, in milliseconds. | 250 |
| `lock_ms` | How long a target has to be in front of the launcher until the lock is complete, in milliseconds. | 1,500 |
| `lock_deg`, `lock_m` | How many degrees to the side and how many metres away the target can be for that. | 12 and 3,000 |
| `decoyed_thousandths` | How likely it is that chaff leads the missile astray, in thousandths. | 700 |
| `jammed_thousandths` | How likely it is that a jammer leads the missile astray when it starts, in thousandths. | 400 |
| `guide` | The function of a mod that says where the missile turns, for example `my_mod:climb`. Then `pursuit` and `gain` count only when that function fails. | No function |

The seat of a launcher locks on an enemy before anybody else, and then on the ship that
is closest to the direction of the launcher. The key "Aim" locks on the ship that is closest to that
direction, also when it is no enemy. The key "Lock-On" picks the next one. A
missile that is fired before the lock is complete flies straight on. An AI pilot locks
only on the ship that it attacks, and it waits for the lock.

A player can aim at a part of the target, such as an engine or a turret. The key "Swap camera shoulder"
picks one part after another. The console command `seat part engine_left` picks the part in the hardpoint
of this name, and `seat part` picks the whole ship again. These rules apply.

- The seat needs the ship as its target, and the sensors need to know what kind of ship it is
  (the level "Identified"). A vehicle without sensors needs only the target.
- In a seat with a missile launcher that works, the target is the ship that the missiles are locked on.
  The lock does not need to be complete.
- In every other seat with guns, the target is an enemy in front of the first gun, at most 12 degrees to
  the side and 3,000 m away. The keys "Aim" and "Lock-On" change it in the same way as a missile lock.
  Jammers and chaff do not disturb this target. The rules are `vehicles.guns.sight_deg`,
  `vehicles.guns.sight_m` and `vehicles.guns.sight_ms`.
- The time for which a target was in front of the guns does not count for a missile. When a launcher
  starts to work again, or when the ship gets its first launcher, the lock starts from 0. A seat whose
  launcher does not work loses its target as soon as the target is no longer in front of the guns.
- Only a part whose hardpoint has the field `half` can be picked, because a shot has to be able to hit
  it. A destroyed part cannot be picked.
- The missiles that the seat fires from then on fly to that part. The hull still stops a missile that
  comes from the wrong side.
- While the pilot aims at a part, the AI gunners of the own ship who attack the same target aim at it too.
- The choice ends when the part is destroyed or when the seat locks on another ship.

The words above the target name the part, and `[ ]` marks its place. When the sensors have scanned the
ship, the words also say how much of the part is left.

The help for aiming is the mark `( )`. A shot hits the chosen part when `+`, the direction of the guns, is
on `( )`. The mark is ahead of a target that moves. Without a chosen part it stands for the middle of the
ship. It is missing while the target is out of range of the guns.

```toml
schema = 1
record = "my_mod:guidance/slow_seeker"

[fields]
pursuit = "lead"
turn_deg_s = 35.0
lock_ms = 2500
```

### Dock ports

A dock port is a hardpoint with the kind `dock`. It looks out of the vehicle along
its own first axis. A ship docks when its pilot presses the key and one of its free
ports is close to a free port of another vehicle, faces it and is slow enough. The
limits are in the section "Docking" of [`RULEBOOK.md`](RULEBOOK.md). A port does
not fit a port that is smaller than itself. The other vehicle then draws the ship to
its port. An enemy ship does not open its ports until it is out of action.

The hulls of the two ships must let their ports come close to each other. The rule
`vehicles.dock.reach_m` says how close. A port on the side of
a ship should therefore be one of the outermost places of that side. The wings of the courier reach
1.6 m past its airlock. A ship whose wings reach farther past its port than this rule says cannot
dock at another ship with a flat side. The check "every ship docks at every other one" in the group `docks` flies
every pair of kjk's ships together, and the hulls have to let the ports come within 2 m.

A port of a station can also lead straight into an area of the game. [`STAR-SYSTEMS.md`](STAR-SYSTEMS.md),
"Ports that lead into an area", describes this. Whoever leaves an escape pod or a boarding pod at
such a port stands in the area, and gets back into the pod from there with the key for seats.

While two ships are docked, people walk through the doorway between their insides. The player sees
the rooms and the people of the other ship through it, hears the people, and can aim at them. A door
of two halves is in the opening until those rooms can be drawn. The camera, the animations and the
sounds go on when the player's character walks through ([`docs/NET.md`](NET.md), "People behind a
doorway").

A mod can shut this doorway. Its record names one of its components in the field `shut_by` of the
port.

```toml
schema = 1
record = "kjk.vehicles:vehicle/courier"

[fields.hardpoints.airlock]
shut_by = "my_mod:hatch"
```

The mod writes the state of the port into the row of the ship. The engine reads only the first byte.

| First byte | Meaning |
|---|---|
| 0, or no row | The port is open. |
| 1 | The ship can dock, but nobody gets through the port. |
| 2 or more | The port takes no ship, and nobody gets through it. |

A shut port lets nobody through in either direction. This is also so for a craft without an inside,
such as an escape pod or a boarding pod. A player in the seat of the pod who presses the use key stays
in the seat. A player on the other side of the port cannot take a seat of the pod. Both read "This
port is shut, so nobody can get through it." The key for the seat is still shown beside the port, so
that the player finds out why the way is blocked.

The other bytes belong to the mod. It can keep there whether the port is locked, hacked, breached or
sealed. The component needs `sync = "all_peers"`, so that the games of the players know the state too.
A port that takes no ship refuses the pilot with the reason `no_clearance`. A mod that decides about
each ship keeps the port at 2, hears `space.dock.requested`, writes 0 for a welcome ship and lets it
dock with `dock_craft`. Every ship can dock at a vehicle that is out of action.

### Carriers

Every vehicle with dock ports can be a carrier. Its fighters are ships with an AI pilot that are
docked at it.

- In a fight the field `docked_at` of a group docks its ships at the ships of another group. Each ship
  gets the first free port that it fits. A ship that finds no port flies at its place in the
  formation.
- The fighters wait in their ports while no enemy is within the range of the carrier's sensors
  (`sensors_m`).
- When an enemy comes, the carrier lets one fighter go after another. The fighter in the first port
  goes first. The rule `vehicles.dock.launch_every_ms` sets the time between two of them.
- A fighter with the order to attack somebody leaves its port at any distance. A fighter with the
  order to follow or to hold its position stays docked until the order changes.
- A ship with a player in the pilot's seat leaves only when the player presses the key.
- AI pilots do not go back into the ports by themselves. A mod can dock and undock a ship
  ([`modding-sdk/vehicle-scripts.md`](modding-sdk/vehicle-scripts.md)).

```toml
[fields.groups.carrier]
ship = "my_mod:vehicle/carrier"
pilot = "kjk.vehicles:pilot/regular"
at_m = [5000.0, 0.0, 0.0]

[fields.groups.fighters]
ship = "my_mod:vehicle/fighter"
pilot = "kjk.vehicles:pilot/regular"
count = 4
at_m = [5000.0, 300.0, 0.0]
docked_at = "carrier"
```

### Docking by force

A ship can be joined to another one against the will of its crew in two ways.

- A boarding pod breaks through the hull. A hardpoint with the kind `breach` is a place
  where that is possible. It has the same fields as a dock port, and its first axis points
  out of the ship. Only a dock port with `breaches = true` docks there. The pilot of the
  pod docks with the same key as at any other port. The other ship may be in a fight.
- A tractor beam pulls a ship to a dock port. It is a part with the effect `tractor_beam`.
  The pilot switches it on with the key for the special part. It takes hold of the ship that
  the missiles are being locked on, or else of the closest enemy or ship out of action. The
  ship has to be in front of a free dock port that it fits, within `reach_m` of it, and must
  not be much faster or slower than the ship with the beam. When the beam ends before the
  ship is at the port, the ship is free again. At the port the ship is held without the
  beam. The pilot of the ship with the beam lets it go with the key that docks. A ship that
  goes out of action lets go too.

The pilot of a ship that is held cannot steer it. The crew can still fire its turrets, and
their shots hit the ship that holds it.

When two ships are joined like this, everybody aboard one of them is an enemy of everybody
aboard the other one. That is also so for players of one session, who are friends at any
other time. It ends when the ships part. Somebody who comes aboard later stands to the
others as the factions do.

People fight in the rooms of a ship as they do in an area. The rooms have the factions, the items and
the Force powers of the area that the ship left. A crew that the computer controls attacks the enemies
who are in the same ship. It does not walk through the doorway to an enemy in the other ship. When two
enemies stand close to each other at the doorway, both of them are taken into the same ship, and they
fight there.

A player or a companion who sits down in the pilot's seat takes the ship. An AI pilot of another side
then leaves the ship and does not come back when the player gets up. A ship that is out of action
because its hull has no points left flies again only after a workshop has repaired it. A ship that
lost its parts, such as the frigate, flies again after somebody has repaired them by hand. The code is
in `crates/sim/src/world/craft_stages.rs`, and the group `ships that are taken` of `kjk sim probes`
plays the whole way.

A pod has no inside. While it is at a port of a ship with rooms, or at a port of a station that
leads into an area, the player in its seat looks through the port. The camera is at the eyes of
the character then, and the view turns to the port once. It stops turning when the player turns the
view by more than 5 degrees. The player sees the rooms and the people in them as through the doorway
between two ships. Nobody sees the player from there, because the people in the rooms see no
opening. When a mod has shut the port, the seat keeps its usual camera. Another camera that the
console asked for stays too. The code is in `crates/game/src/hatches.rs`.

The game draws a small cabin around the player in this time, and not the model of the pod. The cabin
is as large as the first box in `hull`. It has a lamp, and it has a hole of the size of the first dock
port (`VehicleDef::cabin`). The walls reach to the edge of this hole, which the group `walls of pods`
of `kjk sim probes` checks. A pod of a mod gets a cabin without any new field. The port has to be on a
side of this box, and the box must not be turned.

A ship and a station have their rooms only in open space (`STAR-SYSTEMS.md`). A pod that docks beside
the landing pad of the stage `space` therefore keeps its usual camera. To see the view in the game,
start the game with this command. The pod is then in open space, and the waystation is about 15 km
away. The key for docking (`H`) brings the pod to a port of the station when it is in front of it.

```
kjk play --stage space --cmds "wait 3s; vehicle boarding_pod; wait 1s; seat pilot; wait 2s; voyage launch"
```

Who gets up from a seat in a pod comes out behind the port of the other
ship, when that ship has an inside. From there the way back is to take a seat of the pod.
The use key does that while the character is within `vehicles.seats.reach_m` of the port, and the
screen names the key there.

### Tow lines

A ship with a tow line can take something along through space. It is a part with the effect
`tow_line`. kjk has one for small ships, which is the record `kjk.vehicles:part/tow_line`. The command
`vehicle courier_salvage` calls a courier with it.

The pilot presses the key for the special part. The line then takes hold of one of these.

- An object in space. A record can forbid that with `towable = false`.
- A ship that is out of action.
- A ship with nobody in it.

The target that the missiles are being locked on comes first, and then the nearest one in reach. The
pilot reads that it is out of reach when there is none. The next press of the key lets it go.

The line keeps the same room between the two. It pulls when they are farther apart and pushes when
they are closer. What is towed turns its nose to the ship, and its own engines rest. Both feel the
force of the line, so a heavy wreck makes the ship slow. A ship can tow one thing at a time, and
something that is towed cannot tow anything itself.

The line also lets go by itself in these cases.

- The two are much farther apart than the line reaches. Then it tears. The rule
  `vehicles.tow.tears_share` says at how many times its reach this happens.
- The part or the ship with the line does not work any more.
- One of the two docks, lands, or sets out on a way through the star system or on a jump.
- Somebody flies the other ship again.

A wreck does not break up while it is in tow. A cell of open space does not split between two crafts
with a line between them. The numbers are in the section `vehicles.tow` of the rules, and mods hear
the events `space.tow.began` and `space.tow.ended`. The code is in
`crates/sim/src/world/craft_tows.rs`, and the group `tow lines` of `kjk sim probes` checks it. Tow
lines work only in space.

This command takes a picture of a courier that tows another one. The console command `seat special`
does the same as the key.

```
kjk play --stage space --headless --cmds "seat pilot; wait 1s; refit courier_salvage; vehicle courier; wait 1s; seat special; seat camera orbit 120 15 2; wait 8s; screenshot tow; dump tow; quit"
```

### Escape pods and wrecks

An escape pod is a part of the kind `pod`. Its field `pod` names a vehicle with at least one
seat. When somebody leaves the ship in it, the game makes a new vehicle with this record at the
place of the hardpoint. The character sits in its first seat. The pod flies away along the
first axis of the hardpoint. The rule `vehicles.pods.speed_m_s` sets how much faster than the ship
it is then.

A player in a seat leaves in the first pod that has a free way. A player who walks around
inside of the ship has to stand near `enter_at` of a pod. The part is gone after that. A crew
cannot repair it, and only a station with a workshop puts a new pod in its place.

Nobody can leave a ship in a pod while the ship is landing or taking off. The pod would stay behind
in space at a place that nobody can reach. The player reads "Nobody can leave the ship while it is
landing or taking off."

```toml
[fields.hardpoints.pod_left]
kinds = ["pod"]
at = [6.5, 3.2, 0.0]
turn_deg = [90.0, 0.0, 0.0]
enter_at = [6.5, 2.0, -1.0]

[fields.loadout]
pod_left = "kjk.vehicles:part/one_person_pod"
```

A ship without hull points is out of action, and it stays in space as a wreck. With
`breaks_up_ms` in its record it breaks up after that time and is gone. Characters in its seats
leave in its pods before that, and those without a pod drift in space. A ship with an inside, one
that holds another ship and one that is held by another ship stay. A ship that is landing or taking
off does not break up before it has arrived. The ships of kjk do not have
this field, so their wrecks stay. Only the escape pod has it. It breaks up ten seconds after nobody
is in it any more, so that it does not block a dock port. This is also so at a port that leads into an
area. A player who left the pod there has ten seconds to get back into it.

When a ship breaks up, everybody sees some flashes and the pieces of its hull. The game cuts the
model of the ship into 5 to 18 pieces, and a large ship has more of them than a small one. The pieces
drift apart and turn, and they disappear after 22 to 32 seconds. They are only drawn, so ships fly
through them. The code is in `crates/game_vehicles/src/pieces.rs`, and the group `pieces of ships` of
`kjk sim probes` checks it. A mod that wants to leave something behind that ships can use creates an
object when it hears the event `vehicle.destroyed`.

`kjk play --stage wreck:freighter` shows how a ship breaks up. The ship floats beside the landing pad
and is out of action, and it breaks up after 10 seconds. It has no rooms and no escape pods there. The
name behind the colon is the name of a ship of kjk or the ID of a record. These two commands take
pictures of the pieces and of a pilot who drifts in space.

```
kjk play --stage wreck:freighter --headless --cmds "camera 30 -60 15 125 -15 60; wait 3s; screenshot wreck; await /vehicles/pieces > 0 60s; screenshot flash; wait 3s; screenshot pieces; quit"
kjk play --stage wreck:courier --headless --cmds "wait 2s; seat pilot; await /vehicles/pieces > 0 60s; wait 3s; screenshot adrift; quit"
```

#### People who drift in space

Somebody without an escape pod can leave a ship too. This happens in two cases.

- A ship breaks up, and somebody is still in one of its seats.
- A player in a seat of a ship that is out of action holds the key for the pods, and no pod is left.

The character then drifts away from the ship. The rule `vehicles.pods.adrift_m_s` sets how fast. The
pilot of another ship who is within 40 m takes the character on
board with the key for objects, and the character sits in a free seat of this ship. A seat from which
nobody steers is taken first. A seat that is locked, has a check or is only for members of a faction
stays free. Without a free seat the pilot is told that it does not work. Nobody attacks the character
in the meantime, and shots do not hurt it.

The character sits in an object with a seat. It is the record
`kjk.vehicles:object/person_adrift`, and a mod can change it. The field `adrift` of a vehicle names
another object for its crew.

The crew of a ship leaves it too when the ship is out of action and no player is aboard. That is
the AI pilot, the crew of the guns, and every character in a seat who has no player. They leave one
after another until everybody is out or the ship has no more pods. The rule
`vehicles.pods.crew_every_ms` sets the time between two pods. Each pod flies away from the wreck and
waits there. The rule `vehicles.pods.away_m` sets how far it flies. Nobody attacks it. An AI pilot or
gunner has no body in the game, so its pod disappears after some time, as if somebody had picked it
up. The rule `vehicles.pods.crew_adrift_ms` sets this time. A pod with a
character in it stays. The crew stays in the ship while another ship holds it, while its inside
is in use, and while a player is aboard. The field `autopilot` in the record of a pod
names the pilot who flies it. Without this field the pilot of the ship flies it.

### Objects in space

A cargo capsule, a mine, a buoy or a large rock is an object in space. Nobody flies it. A record of
the kind `object` says what it is.

```toml
schema = 1
record = "my_mod:object/lost_cargo"

[fields]
name = "Lost Cargo"
model = "plc_rpcont1"
model_at = [0.0, 0.0, -1.89]
hull_points = 60
signature = 0.6
use_m = 40.0
use_text = "Take the cargo on board"
used_up = true
stays_s = 1800

[[fields.hull]]
at = [0.0, 0.0, 0.0]
half = [0.82, 0.82, 1.89]
```

Only `name` is required.

| Field | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `model`, `model_at`, `model_turn_deg` | The model and where it is. Without a model kjk draws the boxes of the hull. |
| `outside` | The shapes that are drawn when the game does not have the model ("The outside of a ship without a model"). |
| `hull` | The boxes that shots and ships hit. |
| `collision` | The exact shape of a large object, as for a ship (section "The shape of a large ship"). |
| `solid` | Whether ships run into the object. With `false` they fly through it, but shots still hit it. It is `true` without this field. |
| `hull_points` | How much damage the object takes before it is destroyed. Without this field it cannot be damaged. |
| `armour` | How strong the object is, as for a vehicle. It is `light` without this field. |
| `destroyed_sound` | The sound of the object when it is destroyed. It is the name of a sound file of the game. |
| `signature` | How easy it is for sensors to find the object. With 0.5 a ship has to be twice as close, and with 0 no sensor finds it. It is 1 without this field. |
| `blocks_sensors` | With `true` the sensors of ships cannot look through the object. It is `false` without this field. |
| `use_m` | How close the hull of a ship has to be to the middle of the object to use it, in metres. It is 10,000 at most. Without this field nobody can use the object. |
| `used_by` | `key` when a pilot has to press the key for it. `near` when every ship that comes close enough uses it, as with a mine. It is `key` without this field. |
| `use_text` | What the pilot reads who can use the object with the key. It needs `use_m`, and an object with `used_by = "near"` cannot have it. |
| `used_up` | With `true` the object is gone after a ship used it once. It needs `use_m`. It is `false` without this field. |
| `stays_s` | How long the object stays, from 1 to 2,592,000 seconds, which are 30 days. Without this field it stays for good. |
| `seats` | Seats for people who drift in space, each under its own name. They have the fields of the seats of a vehicle, but they control nothing. A ship that uses the object takes the people in it into its own free seats. An object with seats needs `use_m`, and it cannot have `hull_points` or `stays_s`. Without a `model` only the people are drawn. |
| `ports` | Places for ships to dock, each under its own name. They are hardpoints of the kind `dock` or `breach`. A tractor beam can only take an object that has one. |
| `towable` | Whether a ship can take the object in tow with a tow line. It is `true` without this field. |
| `mass_kg` | How heavy the object is for a ship that tows it, in kilograms. It is 1,000 without this field. |
| `scripts` | The scripts of a KOTOR mod (NWScript) for the events `used`, `damaged`, `destroyed`, `docked` and `undocked`. See [`modding-sdk/vehicle-scripts.md`](modding-sdk/vehicle-scripts.md). |

kjk has these objects. A mod can use them as they are, or change them with a record of the same name.

| Object | What it is |
|---|---|
| `kjk.vehicles:object/cargo_capsule` | A container. A pilot takes it on board with the key. |
| `kjk.vehicles:object/mine` | A mine that a ship sets off when it comes closer than 60 m. It is hard for sensors to find, and one shot destroys it. |
| `kjk.vehicles:object/buoy` | A buoy that marks a place. Sensors find it from four times as far away as a normal ship. |
| `kjk.vehicles:object/wreck` | The broken hull of a small ship. A pilot searches it once with the key. |

kjk itself does not say what happens when a ship uses one of them. The mine therefore does no damage
until a mod hears the event `space.object.interacted` and damages the ship. The sample mod
`samples/mods/salvage` shows how.

An object comes into the game in three ways.

- A point of interest has it ([`STAR-SYSTEMS.md`](STAR-SYSTEMS.md), section "Points of interest").
- A script or a module of a mod creates it with `create_object`. It then drifts on with the speed
  that the mod gave it.
- The console command `vehicle` puts it in front of the player. A mine and every other object with
  `used_by = "near"` appears farther away than `use_m` from the ship of the player. Otherwise the ship
  would set it off at once. The mine of kjk appears about 60 m in front of the ship, and it goes off when
  the ship flies closer.

After the key was pressed, the pilot reads for 6 seconds what was in the object. kjk compares the
credits and the items of the pilot one second later with those from before. When the object is gone
and the pilot got nothing, the pilot reads that it was empty. kjk writes neither line when the host
sent the player another message in this second. So a mod can use its own words.

The pilot takes the object that the missiles are locked on, when it is close enough. Otherwise the
pilot takes the nearest one. AI pilots never press the key, but they set off a mine like every
other ship.

What happens next is up to a mod. The event `space.object.interacted` names the ship and the object.
The sample mod `samples/mods/salvage` has containers that a pilot can sell, mines that explode and
rocks that hide a ship from the sensors.

An object that is destroyed, used up or too old disappears, and the event `space.object.destroyed`
says why. The sensors, the marks on the screen and the functions that read vehicles treat an object
like a ship. It has no engine and no side, so AI pilots and gunners do not attack it.

These things are not possible yet.

- A ship cannot push an object away. A solid object stops the ship like a wall does.
- An object does not turn while it drifts.
- An object with `used_by = "near"` deals with one ship at a time. A second ship sets it off only
  after the first one has left.
- The games have no model of an asteroid. A mod has to bring its own.

### Ramps

A ramp is a hardpoint with the kind `ramp`. It leads from the inside of a ship to the
ground beside it. The ramp is down while the ship stands still on the ground, and it goes
up when the ship gets ready to take off. Characters walk over it in both directions. A ship
can have two ramps.

The field `at` is the middle of the doorway at the foot of the ramp, where people step onto
the ground. The first axis of the hardpoint points away from the ship. The doorway has to be
outside of the boxes in `hull`, so that there is room for a character.

There are two ways to connect the ramp to the inside.

- The inside of the ship has the ramp in it. People then walk down on the ramp and step onto
  the ground without a jump. They also see and fight through the doorway.
- The inside has a door at another place. The field `door_at` is then the middle of this
  door. People see the ground at the foot of the ramp through the door, and they see the inside
  of the ship from the foot of the ramp. Whoever walks through the door comes out at the foot of
  the ramp. They walk and look on in the direction in which they saw the ground through the
  door. Shots and blows do not go through such a door.

```toml
[fields.hardpoints.ramp]
kinds = ["ramp"]
at = [3.0, 4.2, -0.9]
turn_deg = [90.0, 0.0, 0.0]
half = [0.5, 0.8, 1.25]
door_at = [3.0, 3.0, 0.25]
```

When the inside is an area of the game, the record names the door in `inside.area.doors`, and
`door_at` is not used. Such a door can look into another direction than the ramp. The door of the
Ebon Hawk is turned by 90 degrees against its ramp, for example.

When something stands at the foot of the ramp, a character comes out beside it. A character
for whom there is no room stays where it is.

### AI pilots

A record of the kind `pilot` is an AI pilot. The field `model` names the way the
pilot flies, and every record needs it. kjk has the models `fighter`, `captain` and `helm`. Every
other field can be missing, and the pilot then has the usual number.

A pilot with the model `fighter` attacks the nearest enemy, breaks away when it gets too close, flies
around other ships, and comes back. These numbers say how well the pilot flies and aims.

| Field of a `pilot` with the model `fighter` | Meaning | Usual number |
|---|---|---|
| `sight_m` | How far away the pilot sees an enemy, in metres. | 8,000 |
| `reaction_ms` | How long it takes until the pilot notices that the enemy turned, in milliseconds. | 400 |
| `aim_error_deg` | How far the pilot aims past the enemy at most, in degrees. | 1 |
| `turn_share` | How much of the ship's turn rate the pilot uses, from 0.1 to 1. | 0.8 |
| `fire_angle_deg` | The pilot fires when the nose is closer to the right direction than this, in degrees. | 3 |
| `fire_range_share` | The pilot fires from this share of the reach of the guns on. | 0.7 |
| `break_m` | The pilot breaks away when the enemy is closer than this, in metres. The sizes of both ships come on top. | 150 |
| `break_ms` | How long the pilot flies away before the next attack, in milliseconds. | 3,500 |
| `chase_m` | From this distance on the pilot slows down to the speed of the enemy, in metres. | 500 |
| `avoid_s` | How many seconds ahead the pilot looks for other ships in the way. | 3 |
| `chaff_m` | The pilot uses the countermeasures when a missile that follows the ship is closer than this, in metres. | 500 |

A pilot with the model `fighter` can also decide to give a fight up. These fields say
when. A pilot whose record has none of them fights until its ship is out of action.

| Field of a `pilot` with the model `fighter` | Meaning |
|---|---|
| `flee_hull_share` | The pilot gives up when less than this share of the hull is left. 0.3 means 30%. It is 0 when it is missing. |
| `flee_odds` | The pilot gives up when its side has less than this share of the strength of both sides. With 0.5 it fights only as long as its side is the stronger one. It is 0 when it is missing. |
| `calls_for_help` | With `yes` a pilot who would give up first calls the ships of its side that are close. It fights on until they come. It is `no` when it is missing. |
| `drops_cargo` | With `yes` a pilot who gives up throws the cargo away, so that the enemies stop to take it. It is `no` when it is missing. |
| `yield_hull_share` | A pilot who gives up and cannot get away surrenders when less than this share of the hull is left. It is 0 when it is missing, and then the pilot never surrenders. |

A pilot who gives up flees when its ship is fast enough to get away. The rule
`vehicles.choices.gets_away` compares its speed with that of its fastest enemy. A pilot who flees
comes back when the hull and the odds are clearly better than in the two fields above. The rule
`vehicles.choices.flees_on` says how much better. Both rules are the same for all pilots. The enemies leave a
ship alone that has surrendered. kjk has the pilots `kjk.vehicles:pilot/trader`,
`kjk.vehicles:pilot/raider` and `kjk.vehicles:pilot/patrol`, which decide like this. The
pilot `kjk.vehicles:pilot/regular` never gives up.

A pilot with the model `fighter` can also evade. It does that when an enemy is behind its ship and
points its nose at it. The pilot then leaves its target for some time. These fields say how it flies
in that time. A pilot whose record has no `evade` does not do it.

| Field of a `pilot` with the model `fighter` | Meaning | Usual value |
|---|---|---|
| `evade` | The pattern. With `weave` the ship swings to the left and to the right. With `spiral` it flies around the straight line. With `jink` it changes to a new direction twice in each swing. | `none` |
| `evade_m` | How close the enemy behind the ship has to be, in metres. | 1,000 |
| `evade_angle_deg` | How far the nose of the enemy can point past the ship, in degrees. | 10 |
| `evade_ms` | How long the pilot evades, in milliseconds. Afterwards it fights for at least as long before it evades again. | 4,000 |
| `evade_turn_deg` | How far the ship turns away from the straight line, in degrees. | 30 |
| `evade_swing_ms` | How long one swing takes, from one side to the other and back, in milliseconds. | 3,000 |

A pilot with a pattern also flies like this when it breaks away from its target and when it flees.
The pilot `kjk.vehicles:pilot/evasive` flies like the regular one and evades with a spiral. The ships
of kjk do not have it, because their fights far away from all players are worked out from measured
fights of the other pilots.

Two more fields work with every model. Each one names a function of a mod
([`modding-sdk/tier3-spec.md`](modding-sdk/tier3-spec.md), section "Functions for AI pilots, gunners
and missiles").

| Field of a `pilot` | Meaning |
|---|---|
| `planner` | A function that says what the pilot does next, for example `my_mod:hunter`. The pilot still flies and aims by its own numbers. |
| `choices` | A function that decides whether the pilot gives a fight up, for example `my_mod:careful`. |

The model `captain` commands a large ship. The captain keeps one side of the ship to the
nearest enemy, so that the turrets on that side can fire. These are its numbers.

| Field of a `pilot` with the model `captain` | Meaning | Usual value |
|---|---|---|
| `sight_m` | How far away the captain sees an enemy, in metres. | 12,000 |
| `keep_m` | How far away from the enemy the ship stays, in metres. | 3,000 |
| `side` | The side that points to the enemy: `front`, `left`, `right` or `rear`. With `broadside` it is the left or the right one, whichever needs the shorter turn. | `broadside` |
| `speed_share` | How fast the ship flies around the enemy, as a share of its top speed. It flies faster while it is too close or too far away. | 0.5 |
| `turn_share` | How much of its turn rate the ship uses, from 0.1 to 1. | 1 |
| `settle_s` | In how many seconds the ship tries to finish a turn. A heavy ship that swings past the direction it wants needs a larger number. | 3 |
| `avoid_s` | How many seconds before a collision the ship turns away. | 8 |
| `chaff_m` | How close a missile has to be until the captain uses the countermeasures, in metres. | 1,000 |

### Orders for a ship

A player in a seat with the channel `helm` or `flight` can give the ship an order. The
ship then flies on in one direction, or it keeps one side to another ship at a distance.
Such an order works in every ship, also in a small one. The order belongs to the ship. It
goes on when the player gets up, and a saved game keeps it. It ends when somebody moves
the ship by hand, and also when the other ship is out of action.

A `pilot` with the model `helm` carries out these orders. It has the numbers
`turn_share`, `settle_s` and `avoid_s` from the table above. A mod can write such a
record for its own ship and name it in the field `helmsman`.

`on_disconnect` in the record of a vehicle says what happens when its pilot loses the
connection. With `wait` the vehicle goes on under its flight assist until the player is
back. With `ai` the pilot in the field `autopilot` takes over. With `despawn` the vehicle
is removed after `despawn_after_s` seconds. It stays in space, and a ship stays for as long as it
has an inside, because nobody could get out of there without the ship.

A mod can choose this for each vehicle, and it can change it at any time. The record names one of the
mod's components in the field `disconnect_by`, such as `my_mod:away`. The mod writes the choice into the
row of the vehicle, for example when it hears `vehicle.pilot_left` with the reason `disconnected`. The
engine reads only the first byte.

| First byte | What the vehicle does |
|---|---|
| 0, or no row | What `on_disconnect` in the record says. |
| 1 | It waits for the player, as with `wait`. |
| 2 | The pilot in the field `autopilot` takes over, as with `ai`. Without that field nothing happens. |
| 3 | It is removed after `despawn_after_s` seconds, as with `despawn`. |

A conversation during the flight keeps everybody in the seats. The pilot cannot steer while the
pilot talks. The ship flies straight on with the throttle that it had when the conversation began,
and a ship with an order goes on with the order. A vehicle that drives on the ground stops.

When the pilot of a ship gets up, the next person in a seat with the channel `flight` steers,
such as the copilot. A ship in space without such a person flies by itself when its record has
`on_disconnect = "ai"`. The pilot in the field `autopilot` then flies while somebody sits in
another seat or a player walks about inside of the ship. This pilot attacks enemies, and without
enemies it stops the ship. The player gets the ship back by sitting down in the pilot's seat. The
AI pilot does not take over while the ship carries out an order, while it is docked, and on the
ground. The freighter and the frigate of kjk have such a pilot. The courier has none, so it goes on
under its flight assist.

### Squads

Several ships that come together form a squad. One of them is the leader. The others keep
their places behind the leader, as a record of the kind `formation` says. When the leader
is out of action, the next ship leads.

| Field of a formation | Meaning | Without the field |
|---|---|---|
| `places` | The place of each ship behind the leader, in metres forward, to the left and up. This field is required. | |
| `row_m` | How far the next row is behind the last ship when there are more ships than places, in metres. | 40 |
| `attackers` | How many ships attack the same enemy while there are other enemies. | 2 |
| `engage_m` | How far from the leader an enemy can be at most for the squad to attack it, in metres. | 4,000 |

Every ship of a squad knows the enemies that the sensors of the others have found.

A player who commands the ship that leads a squad can order all of its ships at once with keys. The
vehicle screen can also give an order to one ship of the squad.

### Ship fights in the place of the turret fights

KOTOR has a turret fight in the module `m12ab`, and TSL has two in `421dxn` and
`505ond`. A mod can put a fight with ships that fly freely in the place of one. This
command makes such a mod.

```sh
kjk mod new my_fight --template encounter --game k1
```

The fight is a record of the kind `encounter`. It needs `groups` with at least one group of enemies.
A fight in the place of a turret fight also needs `replaces` and `ship.ship`.

| Field | Meaning |
|---|---|
| `replaces` | A list of the modules whose turret fight this fight takes the place of. Two mods cannot replace the same one. A fight that waits on a lane between two star systems or at a point of interest has neither this field nor `ship`. |
| `ship.ship` | The ship of the players: a record of the kind `vehicle` or `loadout`. |
| `ship.at_m`, `ship.facing_deg` | Where the ship is at the beginning, in metres in the area of the module, and where it looks, in degrees to the left of the X axis of the area. All numbers are 0 when they are missing. |
| `ship.seat` | The seat of the first player. Without this field it is the seat that steers. |
| `groups` | The other ships. Each group has a name of its own. |

These are the fields of a group. A group needs `ship` and `pilot`.

| Field | Meaning |
|---|---|
| `ship`, `pilot`, `count` | The ship, its AI pilot, and how many of them come. `ship` is a record of the kind `vehicle` or `loadout`. A group can have 1 to 32 ships, and it has 1 when `count` is missing. |
| `side` | `enemy` or `ally`. Allies come behind the ship of the players and fly with it. It is `enemy` when it is missing. |
| `at_m`, `facing_deg` | Where the first ship comes, in metres forward, to the left and up from the ship of the players, and where it looks, in degrees to the left of where the ship of the players looks. They are `[2000, 0, 0]` and 180 when they are missing. The ships then come from the front and fly towards the ship of the players. |
| `after_s` | How many seconds after the beginning of the fight the group comes, from 0 to 3,600. It is 0 when it is missing. |
| `formation` | How the ships of the group fly together: a record of the kind `formation`. It is `kjk.vehicles:formation/arrowhead` when it is missing. |
| `hull` | How much of its hull the first ship and the last ship of the group have left, such as `[0.9, 0.4]`. The ships between them have something in between. It is `[1, 1]` when it is missing. |
| `adrift` | How many ships of the group are out of action already when it comes. They are the last ones of the group, and they float in space. It is 0 when it is missing. |
| `faction` | The faction of the ships, as the number of a row in `repute.2da`. Without this field enemies have the hostile faction 1. Only a fight in open space can have this field. |
| `attacks` | The name of another group that these ships attack from the beginning. That group has to come at the same time, and the two factions have to be enemies. |
| `docked_at` | The name of another group at whose ships these ships are docked in the beginning. That group has to come at the same time and be on the same side. See "Carriers". |

At a point of interest three of these fields have another meaning. `at_m` is measured
from the point of interest, along the axes of the star system. `facing_deg` is measured
from the X axis of the star system. `after_s` counts from the moment when the first
player comes there. The section "Points of interest" in
[STAR-SYSTEMS.md](STAR-SYSTEMS.md) has an example.

The fight is in open space, so nothing of the area stops a ship or a shot. The sky of the area
stays around the camera, so no ship reaches it. In `m12ab` it has the stars, the planets and the
large ship in the distance. In `505ond` it has the clouds and the hills on the horizon. The ships
fly through the ground and the buildings there.

The first player gets the seat in `seat`. The other players and the companions who
follow get the other seats, and seats with turrets come first. A companion never gets a
seat that steers. Players for whom the ship has no seat do not take part.

The story goes on as in the usual fight. The scripts of the module belong to the
enemies of KOTOR's own fight, and there can be more or fewer of those than of the ships
of the mod. kjk therefore reports the enemies in proportion. With 12 ships in the
place of 6 fighters, the script of one fighter runs for every second ship. When all enemy
ships are out of action, all scripts have run. When the ship of the players is out of
action, the script for the loss runs. The game can be saved during the fight, which
KOTOR does not allow in its own.

This command plays the fight five times without a player and without the game. It shows
how hard the fight is.

```sh
kjk mod fight my_fight
```

The ship of the players flies by itself in it, as when its pilot has lost the
connection, and its crew fires the turrets. For each time the command prints whether the
fight was won, how long it took, how much of the hull was left and when the first enemy
was out of action. A player who flies well does better than the pilot of the test. With
`--runs 20` it plays the fight 20 times.

### Fights that no player sees

The ships of the traffic also fight where no player is. kjk does not simulate such a
fight shot by shot. It works the whole fight out at once, in steps of a second. Each
ship attacks one enemy, and its attacks take away points from the shields and the hull.
The pilots decide with the same fields as above whether they flee, call for help or
surrender.

How well one ship hits another one is in a record of the kind `duel`. A pilot that has no such
record uses the record of another pilot in the same ship, and the numbers change with how well the
two pilots aim. A mod that adds a ship should measure these records. Without them the numbers are
only estimated from the guns and the pilot. In our eight test fights the estimate named the same
winner as the full fights, but the stronger side won up to 30% fewer of them.

A `duel` needs `ship`, `pilot` and `target`.

| Field of a `duel` | Meaning |
|---|---|
| `ship`, `pilot`, `target` | The ship that attacks, its AI pilot, and the ship that it attacks. |
| `against` | The AI pilot of the ship that it attacks. How well that pilot flies changes how often the ship hits. A record without this field counts for every pilot that has no record of its own. |
| `pass` | How well the ship hits when both groups pass each other at the beginning. |
| `turn_s` | How many seconds pass from the beginning until its first attack run after that. It is 30 when it is missing. |
| `meet_s` | How many seconds pass until two ships meet, after one has turned on the other. It is 6 when it is missing. |
| `keeps_s` | How many seconds the ship keeps its target in sight on average. It is 100 when it is missing. |
| `open` | How well it hits a target that attacks nobody, or that attacks a third ship which does not fight back. |
| `busy` | How well it hits a target while that target and a third ship attack each other. |
| `held` | How well it hits a target that has just turned on it, when the two meet. |
| `late` | How well it hits a target that attacked it first, when it has turned on that target and the two meet. |
| `duel` | How well it hits when both have attacked each other for more than 15 seconds. |
| `chase` | How well it hits a target that flees. |
| `beside` | How well its turrets hit other enemies than the target of its pilot. |

The fields from `open` to `beside`, and `pass`, have four fields of their own. `points`, `hit` and
`runs` are required.

| Field | Meaning |
|---|---|
| `points` | How many points the shots take away in a second, on average over many attacks and the pauses between them. For `pass`, `held` and `late` it is the number for the whole attack instead. |
| `hit` | How many points a single hit takes away. |
| `runs` | Five numbers: how many points a single attack run takes away. A run has one of these five sizes, and each is as likely as the others. |
| `lasts` | Five numbers: how many seconds a run of each size takes. They are `[0, 0, 1, 3, 6]` when they are missing. |

A ship never hits with a kind of attack that its record leaves out.

### Handling models

The field `model` of a handling record names the handling model. kjk has six.

- `hover` moves vehicles that float over the ground. It needs `hover_height_m`,
  `top_speed_m_s`, `accel_m_s2` and `turn_deg_s`.
- `space` moves ships in a vacuum. It needs `top_speed_m_s`, `accel_m_s2`, `brake_m_s2`,
  `pitch_deg_s`, `yaw_deg_s` and `roll_deg_s`. Its field `assist` says what the flight
  computer does. With `velocity` the ship keeps the speed of the throttle and stops every
  drift. With `cruise` it flies where its nose points, as in an arcade game. With `rate` it
  only stops turning, and with `off` it does nothing, so the ship flies as Newton says. With
  `hover` it keeps the ship level and at the height `hover_height_m` over the ground or over a
  deck. A ship with any other assist does the same while its landing gear is out. The order for
  the helm is a sixth way to fly. It is not a word of this field, because every ship can have
  it: the ship then steers itself, and its own assist carries that out.
- `atmosphere` moves ships in air. It needs `top_speed_m_s`, `stall_speed_m_s`,
  `accel_m_s2`, `brake_m_s2`, `pitch_deg_s`, `yaw_deg_s` and `roll_deg_s`. The wings
  carry the ship from its stall speed on. With `repulsor_m_s2` the ship also has
  repulsors. When they are stronger than the gravity, the ship can hover, and it can
  take off and land straight up and down. A ship without repulsors has to speed up on
  the ground first. When it gets too slow in the air, it sinks and its nose falls
  until it is fast enough again.
- `wheeled` moves vehicles with wheels or tracks. It needs `top_speed_m_s`,
  `accel_m_s2` and `turn_deg_s`. Each wheel has its own spring, so the vehicle leans
  and nods. With `steering = "wheels"` the vehicle has to drive to turn, and
  `turn_radius_m` is its tightest turn. With `steering = "tracks"` it turns on the
  spot. A vehicle whose wheels are in one line, such as a motorcycle, leans into its
  turns and does not fall over.
- `walker` moves machines on two or more legs. It needs `height_m`, `stride_m`,
  `top_speed_m_s`, `accel_m_s2` and `turn_deg_s`. The machine goes in whole steps and
  stops with its feet on the ground. It does not climb a slope that is steeper than
  `climb_deg`. When the record names a model, the model's own walking animation takes each step at
  the same time as the machine does.
- `rail` moves trains and racers along a path. It needs `top_speed_m_s` and
  `accel_m_s2`. With `driver = "itself"` it goes at its top speed without a pilot. `half_width_m` says how far a
  pilot can steer to each side of the path.

These numbers are in the records of more than one model. The table has the value that the model takes
when the record does not name the number. An empty cell means that the model does not have the number.

| Number | Meaning | `hover` | `space` | `atmosphere` | `wheeled` | `walker` | `rail` |
|---|---|---|---|---|---|---|---|
| `top_speed_m_s` | The speed at full throttle. | required | required | required | required | required | required |
| `boost_speed_m_s` | The speed while the boost key is held. A vehicle with 0 has no boost. | 0 | 0 | 0 | 0 | 0 | 0 |
| `reverse_speed_m_s` | The speed backwards. | 6 | 0 | 0 | 6 | 2 | 0 |
| `strafe_speed_m_s` | The speed to the sides. A ship in space also moves up and down with it. | 0 | 0 | 0 | | | |
| `accel_m_s2` | How much faster the vehicle gets each second. | required | required | required | required | required | required |
| `brake_m_s2` | How much slower the vehicle gets each second when the pilot brakes. | 25 | required | required | 12 | 8 | 15 |
| `coast_m_s2` | How much slower the vehicle gets each second when the pilot lets go of the throttle. | 6 | | 8 | 2 | | 2 |
| `boost_accel_mul` | How many times faster the vehicle speeds up while the boost key is held. | 1.5 | 2 | 2 | 1.5 | 1.5 | 1.5 |
| `turn_deg_s` | How many degrees the vehicle turns in a second at most. | required | | | required | required | |
| `pitch_deg_s`, `yaw_deg_s`, `roll_deg_s` | How many degrees the ship pitches, yaws and rolls in a second at most. | | required | required | | | |
| `turn_response_hz` | How quickly the vehicle begins and ends a turn. A heavy vehicle has a small number. | 8 | 4 | 4 | 8 | 4 | |
| `strafe_accel_m_s2` | How strong the thrusters to the sides, up and down are. | | 10 | 0 | | | |
| `hover_height_m` | How high the middle of the vehicle floats over the ground. A ship floats only while its landing gear is out, and a ship with 0 has no landing gear. | required | 0 | | | | |
| `height_m` | How high the middle of the vehicle is over the ground or over the path. | | | | | required | 0 |
| `spring_hz` | How stiff the springs or the legs are. | 4 | | | 1.8 | 1.5 | |
| `damping` | How fast the vehicle stops swinging up and down. With 1 it does not swing at all. | 0.7 | | | 0.5 | | |

These numbers are in the records of one model.

| Model | Number | Meaning | Without the number |
|---|---|---|---|
| `hover` | `grip_hz` | How quickly the vehicle stops sliding to the side. With a small number it drifts through turns. | 3 |
| `hover` | `tilt_response_hz` | How quickly the vehicle leans the way the ground does. | 6 |
| `hover` | `air_control` | How much of the throttle and of the grip is left when there is no ground below, from 0 to 1. | 0.25 |
| `hover` | `jump_speed_m_s` | The speed upwards of a jump. A vehicle with 0 cannot jump. | 0 |
| `space` | `assist` | What the flight computer does: `velocity`, `cruise`, `rate`, `off` or `hover`. | `velocity` |
| `space` | `assist_off` | What is left of the flight computer while the pilot holds the key that switches it off: `rate` or `off`. | `rate` |
| `atmosphere` | `stall_speed_m_s` | The speed from which on the wings carry the ship. | required |
| `atmosphere` | `climb_speed_m_s` | The speed straight up and down with the repulsors. | 0 |
| `atmosphere` | `repulsor_m_s2` | How hard the repulsors push the ship up. A ship with 0 has none. | 0 |
| `atmosphere` | `most_lift_g` | How many times the weight of the ship its wings carry at most. With a small number the turns are wide at a high speed. | 4 |
| `atmosphere` | `level_hz` | How quickly the wings become level again when the pilot does not roll. A ship with 0 stays as it is. | 1 |
| `wheeled` | `steering` | `wheels` or `tracks`. | `wheels` |
| `wheeled` | `turn_radius_m` | How wide the tightest turn of a vehicle with wheels is, from the middle of the circle to the vehicle. | 5 |
| `wheeled` | `grip_m_s2` | How well the wheels keep the vehicle from sliding to the side. With a small number the turns are wide at a high speed. | 9 |
| `wheeled` | `travel_m` | How far a wheel can move up from its place, and how far down. | 0.25 |
| `wheeled` | `body_roll` | How much the body leans in turns, from 0 to 1. With 1 a high and narrow vehicle can fall over. | 0.3 |
| `walker` | `stride_m` | How far the machine comes with two steps, one of each foot. | required |
| `walker` | `sway` | How much slower the body is while a foot comes down, from 0 to 0.6. | 0.25 |
| `walker` | `turn_stride_deg` | How many degrees the machine turns with two steps on the spot. | 60 |
| `walker` | `follow_ground` | How much the body leans the way the ground does, from 0 to 1. | 0.2 |
| `walker` | `climb_deg` | The steepest slope that the machine walks up, in degrees. | 40 |
| `rail` | `driver` | Who sets the speed: `pilot` or `itself`. | `pilot` |
| `rail` | `half_width_m` | How far the vehicle can go to each side of the path. | 0 |
| `rail` | `side_speed_m_s` | How fast the vehicle goes to the side. | 0 |
| `rail` | `side_response_hz` | How quickly the vehicle begins and ends its way to the side. | 6 |
| `rail` | `bank` | How much the vehicle leans into the curves of the path, from 0 to 1. | 0 |

`kjk mod check` lists every name that a model knows when a record has an unknown one, and it says
which values a number can have. No speed can be higher than the rule for the model in the section
"Speed Limits" of [`RULEBOOK.md`](RULEBOOK.md).

The sample mod `samples/mods/desert-machines` has a vehicle for each of the last two models. One is a
droid on four legs that a character steers from a distance. The other one is a tram that follows a
round track through the Dune Sea.

A mod can add handling models of its own. A native crate implements the trait
`HandlingModel` and registers it with `EngineBuilder`.
[`docs/modding-sdk/native/README.md`](modding-sdk/native/README.md) explains how a project builds a
program with such a crate. A `.kjkmod` declares the model in
`[vehicle.handling.<name>]` of its `mod.toml`, and its WASM module works out the
accelerations. A record then says `model = "<mod id>:<name>"`. The sample
`samples/mods/podracer` is a racer with two engines, and
[`modding-sdk/tier3-spec.md`](modding-sdk/tier3-spec.md) explains the section.

### Paths

A record of the kind `path` is a way through an area. Its field `points` is required. It is a list of
places in metres of the area, and the path is a smooth curve from one place to the next. A path needs
at least 2 places. With `closed = true` it goes back from the last place to the first one, and it
needs at least 3 places. A new vehicle on a
path begins at the place of the path that is nearest to it.

When several areas are open at a time, a path can lead through a doorway into the next area. The
vehicle follows it there. All places of the path are in metres of the area in which the vehicle
began, also those behind the doorway. This works at the doorways through which players walk from one
area into the next without a loading screen. The areas of KOTOR and KOTOR 2 have no such doorways.

```toml
schema = 1
record = "my_mod:path/round_trip"

[fields]
closed = true
points = [[60.0, 0.0, 1.0], [0.0, 60.0, 1.0], [-60.0, 0.0, 1.0], [0.0, -60.0, 1.0]]
```

### Running people over

A vehicle that drives into a character fast enough hurts the character. The rule
`vehicles.run_over.least_m_s` is the lowest speed at which this happens. For every metre per second
above it the damage grows by the rule `vehicles.run_over.damage_per_m_s`. The damage is bludgeoning
damage, so resistances to it help. The character is also thrown away from the vehicle and knocked
down for the time in the rule `vehicles.run_over.knockdown_ms`. The same driver cannot hurt the
character again within the time in the rule `vehicles.run_over.again_ms`.

A slower vehicle only pushes the character aside. So does a ship that lands on somebody. A
vehicle passes over a character that already lies on the ground. A creature that is ridden does
not run anybody over.

The driver counts as the attacker, so the victim's friends know whom to attack. With friendly
fire off, a vehicle does not hurt the driver's own party. A vehicle that rolls without a driver
hurts everybody. The numbers are in the section `vehicles.run_over` of the rules.

### Pistols from open seats

A character in an open seat can fire a blaster pistol, or one in each hand, while the vehicle drives.
Both seats of the speeder bike are open. The seat must not have guns of its own, because the attack
key fires those. The attack key first takes the pistol out and then fires it. The key that takes a
weapon out and puts it away works in the seat too. The bolt goes to the crosshair and has the speed of
the vehicle on top of its own speed. The shots spread like those of a character who stands on the
ground, also when the vehicle is fast. Feats for blasters work as on foot. Rifles, lightsabers,
grenades and Force powers do not work in a seat.

A companion in an open seat fires its pistol at the enemies that it sees. The right arm of a
character with a drawn pistol points where the character looks, and does not hold on to the vehicle.

A character in a closed seat uses none of its own weapons. Characters outside of the vehicle do not
fight that character. They fight the vehicle. In the classic combat mode such a character takes no
part in the rounds.

### What people on foot do about vehicles

Characters that nobody plays watch the vehicles near them. These rules are in the section
`vehicles.minds` of the rules.

1. **They jump aside.** A character looks at each vehicle that will run into it soon (`dodge_ms`).
   Some of the characters run out of the way, to the nearer side (`dodge_share`). The rest do not
   notice the vehicle in time. A character decides again after some seconds (`dodge_dice_ms`).
2. **They run away.** A character flees from an enemy vehicle with guns that comes close (`flee_m`)
   when the character's weapon does nothing to that vehicle. Companions stay with the party.
3. **They shoot.** A character with a blaster shoots at an enemy vehicle that its bolts can hurt, when
   no other enemy is closer. It aims ahead of a vehicle that moves.
4. **They get in.** When an enemy vehicle is near (`alarm_m`), a character gets into a free seat with
   guns that is close to the character (`board_m`). It also gets into a free pilot's seat when the record of the vehicle has the field
   `autopilot`, and then this AI pilot flies the vehicle. Companions wait for an order from the player.

A character does none of this during a scene or a conversation, or while a script tells it to use a
certain attack.

### Hand weapons against vehicles

A blaster bolt of a character hits the first vehicle in its way. What it does there is in the
record `kjk.vehicles:shot/small_arms`. It takes 6 points from the hull of a vehicle with light
armour, such as a speeder bike, and 2 points from a fighter. It does nothing to a tank or a
warship. Bolts do not hit the vehicle that the character sits in or a vehicle whose crew the
character cannot hurt. A mod changes the numbers with records of the same names.

### Touching down

A ship has touched down when its belly is on the ground, the ground is not too steep, and the ship
does not sink too fast. The rules `vehicles.landing.slope_deg` and `vehicles.landing.sink_m_s` set
these limits. Rays under the four corners of the hull look for the ground. On uneven ground a ship
also stands when only a part of its hull is on the ground, because it can sink no further.

In air every ship can do this. In space a ship needs landing gear, which is the field
`hover_height_m` of its handling record. The courier, the freighter and the boarding pod have it.
While the pilot holds the key for the gear, the ship becomes level and floats at this height over
what is below it. The key that moves the ship down brings it to the ground, and after that the
ship stands there without the gear.

A ship can also touch down on another craft, such as the deck of a carrier. The other craft then
takes it along (`AttachSlot::Deck`). The ship leaves the deck when its pilot goes ahead, back or
up, and it starts with the speed of the deck. A craft never runs into the ships that it takes
along, neither on its deck nor at its dock ports.

### The sounds of vehicles

Engines, guns, hits, parts and ships that break up make sounds. The view works them out from what
the players see, so the simulation does not know them. The code is in
`crates/game/src/ship_sounds.rs`.

**Engines.** An engine is heard while somebody sits in the vehicle or flies it. The engines of a
ship with rooms also run while its crew walks about in space. An engine is louder and higher when
the pilot asks for more thrust, and boost makes it 18% higher. The engines of large ships sound
lower than those of small ones. A vehicle whose engines are all broken is silent, and so is a ship
that is docked. The player hears the 8 loudest engines at the same time.

The field `engine_sound` of the vehicle names the sound. It can be a sound file of the game or one
of the three engines that kjk makes itself.

| Name | Sound | Used without the field by |
|---|---|---|
| `ion` | A deep rumble with a hiss. | the handling models `space` and `atmosphere` |
| `repulsor` | A hum. | the handling models `hover` and `rail` |
| `motor` | A motor that knocks. | all other handling models |

**Parts.** The field `audio` of a part has a sound for each of these moments. `engine` replaces the
sound of the vehicle's engine, and `engine_loop` is another name for it. `active` plays when the effect of the part begins. `breaks` plays
when the part breaks.

```toml
[fields.audio]
engine = "ion"
breaks = "my_mod_bang"
```

**Distance.** In space sounds go 10 km far. In air they go 1.2 km far. Each sound is as loud as it
can be within a certain distance and becomes softer behind it. In space this distance is 120 m for
guns and hits, 40 m for parts and 400 m for a ship that breaks up. In air it is 40 m for guns, 30 m
for hits, 10 m for parts and 120 m for a ship that breaks up. For engines it is twice the size of
the vehicle, but at least 25 m in space and 4 m in air.

**Speed.** A vehicle that comes closer sounds higher, and one that goes away sounds lower. In air
kjk uses the real speed of sound, which is 343 m/s. In space it uses 1,200 m/s, because ships are
so fast that they would all sound as high as possible with the real number. A sound becomes at most
twice as high and at least half as high.

**Inside of a ship.** The hull takes the high notes away from a sound that goes through it. Somebody
in a room or with the camera `cockpit` hears the own ship with 70% of its loudness and without the
notes above 1,400 Hz. Sounds from outside of the ship have 50% of their loudness, and the notes above
700 Hz are gone. The room inside of the ship then adds its echo to what is left.

**Walls and echo.** On the ground a wall muffles the sound of a vehicle behind it, and the sound can
come through an open doorway instead. Vehicles far away lose some of their high notes. Open space has
no walls and no echo. `docs/SOUND.md` describes this under "Ships and vehicles".

**Sound in space.** The page Options > Sound > Advanced Sound has the button "Sound in Space" with
three choices. The setting is `sound.space`. It changes only what is heard of ships in space.

| Choice | Value | What the player hears |
|---|---|---|
| Cinematic | `cinematic` | The engines and guns of all ships. This is the default. |
| Cockpit | `cockpit` | The own ship and what hits it, both as heard through the hull. |
| Vacuum | `vacuum` | Nothing with a camera outside of the ship. Inside of a ship it is the same as Cockpit. |

`dump` lists the engines that are heard under `sound.ships`, with the style and with what the hull
leaves. The group `ship sounds` of `kjk sim probes` checks the styles, the hull, the echo, the
distance, the speed and the engines that kjk makes.

### Mounts

A record of the kind `mount` lets characters ride a creature. The creature stays an
ordinary creature with its own model, health and scripts. While a player steers it,
it goes where the player wants and does nothing by itself. A mount needs `name`, `creatures`, `gaits`
and `seats`.

| Field | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `creatures` | A list of the creatures that the record is for. Each is the name of a `.utc` file without the ending. A creature can be in one mount record only. |
| `size_m` | How long, wide and high the creature is, in metres. It is `[2.5, 1.2, 2.0]` when it is missing. |
| `accel_m_s2`, `brake_m_s2` | How much faster and slower it gets each second. They are 3 and 5 when they are missing. |
| `turn_deg_s` | How many degrees it turns in a second. It is 90 when it is missing. |
| `reverse_m_s` | How fast it goes backwards, in metres per second. It is 1 when it is missing. |
| `rest_s` | How many seconds it takes to get its whole stamina back. It is 30 when it is missing. |
| `gaits` | The ways to go, each under its own name. At least one gait has to be without `stamina_s`. |
| `seats` | The seats, as in a vehicle. A mount needs at least one. The places are in metres from the ground between the creature's feet. |
| `mass_kg` | How heavy the creature is, in kilograms. The usual value is 500. |
| `max_mass_kg` | The mass that the creature can have with its parts. Without this number there is no limit. |
| `hardpoints` | The places for a saddle, a barding, saddlebags and other parts, each under its own name. |
| `loadout` | The part that the creature has in each hardpoint when the game sees it for the first time. |

These are the fields of a gait. Only `speed_m_s` is required.

| Field | Meaning |
|---|---|
| `speed_m_s` | How fast it is, in metres per second. The rule `vehicles.limits.mount_m_s` is the highest speed that a gait can have. |
| `stamina_s` | How many seconds the creature can go on like this. A gait without this number never tires it. |
| `turn_deg_s` | How far the creature turns in a second in this gait, when that is another number than the creature's own. |
| `legs` | `walk` or `run`, the animation of the legs. Without it the slowest gait walks and the others run. |

The forward key asks for the fastest gait that does not tire the creature. The boost
key asks for the fastest gait of all, and the brake key for the slowest one. A
creature that is out of breath can go fast again when it has a part of its stamina back. The rule
`vehicles.mounts.recovered` says how much.

A creature has parts in the same way as a vehicle. A saddle, a barding and a saddlebag are
records of the kind `part`, and each says in `kind` where it fits. This example is for the bantha of
the sample project Settlers. The mod adds a place for a saddle to it, and a saddle that makes the
bantha 25% faster. Its `mod.toml` names `settlers` in `mods` under `[requires]`, so the game reads
the records of Settlers first.

```toml
schema = 1

[[records]]
record = "settlers:mount/bantha"
[records.fields]
loadout = { saddle = "my_mod:part/racing_saddle" }
[records.fields.hardpoints.saddle]
kinds = ["saddle"]
at = [0.2, 0.0, 2.1]
half = [0.5, 0.4, 0.1]

[[records]]
record = "my_mod:part/racing_saddle"
[records.fields]
name = "Racing saddle"
kind = "saddle"
mass_kg = 15.0
tuning_deltas = { top_speed_mul = 1.25 }
```

- `top_speed_mul` and `top_speed_add_m_s` change the gaits that never tire the creature.
  `boost_speed_mul` and `boost_speed_add_m_s` change the gaits that tire it. `accel_mul` and
  `turn_mul` work as in a vehicle.
- The mass of the parts makes the creature slower to get faster and to stop. With saddlebags that are
  as heavy as the creature it needs twice as long.
- A part is drawn at the place `at` of its hardpoint with its own model. A part without a model is
  drawn as a box of the size `half`. The parts do not follow the movement of the creature's back.
- Shots and blows hit the creature and never its parts. A barding does not change the damage in a
  fight by itself. A mod can change the damage with its function `kjk_on_damage`.
- A creature cannot have a place for a weapon, a dock port, a ramp or an escape pod.
- A dead creature keeps its parts. They come along when the creature goes to another area, and they
  are in saved games.
- A creature of a saved game keeps its parts when a mod changes the hardpoints of the record. A part
  whose hardpoint is gone is not drawn. It still changes the numbers of the creature, until somebody
  puts other parts on the creature. A new hardpoint is empty in a saved game. Vehicles work in the
  same way.
- `refit <loadout>` puts the parts of a `loadout` record on the creature that the player rides. The
  field `vehicle` of this record names the mount.

An enemy does not let anybody ride it, and a creature that becomes an enemy throws its
riders off. A creature cannot be mounted during a conversation. A member of the party
cannot be a mount.

Force powers and other effects change the speed of a creature while somebody rides it, in the same way as
when nobody does. Affliction and Plague make every gait slower, and Force Speed makes every gait faster. A
creature that is stunned, gripped, held in stasis or knocked down stops at once, and it does not turn. The
rider stays in the saddle and can ride on when the effect ends.

A creature that somebody rides comes along when its riders go to another area. All riders who go
sit in their seats there. A rider of another group, who stays, gets off first. The creature keeps
its health and its breath. A creature that nobody rides stays in its area, and it is there when
the party comes back. The game loads the models of all creatures with a mount record together
with each area.

When the crosshair is on a creature that can be ridden, its actions have an entry
"Ride". It is the first entry when the creature has no conversation of its own. When
the creature has one, "Dialog" stays first, and "Ride" is the last entry.

## Events, damage and orders for mods

Scripts and modules hear what happens to vehicles, for example who gets in, what a hit took and
which ship docked. The topics begin with `vehicle.` and `space.`. The table with their facts is in
[`modding-sdk/tier2-spec.md`](modding-sdk/tier2-spec.md), section "Events".

What a hit does is worked out in three steps.

1. The rules of damage say what the hit takes from the shield of the side that was hit, from the
   hull, and from the part at that place. A native crate can put other rules in their place. It implements
   the trait `DamageRules` and registers it with `EngineBuilder`. Only one crate of a program can
   do this.
2. Each mod with a hook for hits can change or cancel the result. The hook is asked only for a
   vehicle that has a component of the mod. The mods are asked in the order of their priority. The
   function for a WASM module is `kjk_on_craft_damage` ([`WASM.md`](WASM.md), section "Vehicles").
3. The host takes the points away and sends the event `vehicle.damaged`.

Fights that no player sees (section "Fights that no player sees") use only the rules of kjk for
damage. They ask the function of a mod that decides whether a pilot gives up. They do not ask the
functions that make plans, pick targets for gunners or guide missiles.

A mod can also add a part whose work a function of its module does. The record of the part names
the function with `hook`. The sample mod `samples/mods/cloak` has a part that hides a ship, and
`samples/mods/customs` has a scanner that finds smuggled goods.
[`modding-sdk/tier3-spec.md`](modding-sdk/tier3-spec.md), section "Parts with a function",
explains it.

A module can also decide for AI pilots, AI gunners and missiles. The records of the pilot, of the
gunner and of the guidance name the functions. The same file explains them in the section
"Functions for AI pilots, gunners and missiles".

Scripts and modules can read vehicles and change them. They can create vehicles, give orders to AI
pilots, put characters into seats, change parts, let a ship dock and send it on a journey. The
host carries out every order at the end of the tick, and it tells the mod when an order is not
possible. The functions for scripts are in
[`modding-sdk/tier2-spec.md`](modding-sdk/tier2-spec.md), section "Vehicles", and those for modules
in [`WASM.md`](WASM.md), section "Vehicles". The NWScript files of KOTOR mods have functions of the
same kind, and [`modding-sdk/vehicle-scripts.md`](modding-sdk/vehicle-scripts.md) explains them.

A mod can also give a seat a task of its own, such as looking after the sensors. The seat gets a
channel of the mod, and the mod has keys that work only in such a seat. The field `camera` of the
seat says where the camera is. [`MODS.md`](MODS.md) explains the keys in the section "Keys for a
seat in a vehicle".

These things are not possible.
- A mod cannot put a vehicle at another place. It gives an order to the pilot instead.
- A mod can remove only the vehicles and objects that it created.
- A mod cannot seat somebody in a ship with rooms inside, and it cannot let somebody out of one.
  Characters walk there.
- An AI character does not press the keys of a mod in a seat.

## What vehicles do not do

The design of vehicles does not ask for these things, and kjk does not have them.

- AI pilots do not take people on board who drift in space, and they do not use tow lines. A mod can
  put a character who drifts into a seat of another ship.
- A fighter that a carrier launched does not dock again by itself after the fight. A mod can order it
  to dock.
- Ships of kjk that are out of action stay as wrecks, because players can board them. A mod can give
  a ship `breaks_up_ms`.
- Somebody in the cockpit sees the people in the room of the ship, but does not hear their footsteps
  and cannot choose them as a target. They are in another cell.
- A missile has no sound of an engine. Its launch and its hit have sounds.
- The operator of a droid also turns when the player looks around.
- The parts on a creature keep their place on its body, but they do not bend with its back.
- A script can choose the AI gunner of a turret, but it cannot ask which gunner was chosen.

## Values for screens and mods

A drawing module of a mod can also read the ships around, the parts of the player's ship and the star
systems. It needs the capability `kjk.view_vehicle@1` ([`WASM.md`](WASM.md), section "Drawing vehicles
and star systems"). The sample mod `samples/mods/customs` has a scanner that lists the ships around.

The game writes these values for layouts and view mods. On foot only
`core.vehicle.seated` is there.

| Key | Value |
|---|---|
| `core.vehicle.seated` | Whether the player sits in a vehicle. |
| `core.vehicle.name` | The name of the vehicle. |
| `core.vehicle.seat` | The name of the seat in the record, such as `pilot`. |
| `core.vehicle.steering` | Whether the player steers. |
| `core.vehicle.speed_m_s` | The speed in metres per second. |
| `core.vehicle.speed_ratio` | The speed as a share of the top speed. With boost it is more than 1. |
| `core.vehicle.throttle` | From -1 (back) to 1 (ahead). |
| `core.vehicle.boost`, `core.vehicle.brake` | Whether these keys are held. |
| `core.vehicle.assist` | Whether the flight assist is on. |
| `core.vehicle.hull`, `core.vehicle.hull_ratio` | What is left of the hull. A vehicle that cannot be damaged has neither. |
| `core.vehicle.shield_front`, `core.vehicle.shield_rear`, `core.vehicle.shield_left`, `core.vehicle.shield_right` | What is left of the shield on each side. A vehicle without a shield generator has none of them, and one with two shields has only the first two. |
| `core.vehicle.stamina` | What is left of a mount's stamina, from 0 to 1. A vehicle has none. |
| `core.vehicle.lock` | How much of the lock of the seat's missiles is done, from 0 to 1. It is there only with a target. |
| `core.vehicle.target`, `core.vehicle.target_m` | The name of that target and how far away it is in metres. |
| `core.vehicle.target_part` | The part of the target that the seat aims at. It is missing when it aims at the whole ship. |
| `core.vehicle.jammed` | Whether the jammer of an enemy keeps the missiles of the seat from getting locked. |
| `core.vehicle.missiles` | How many missiles follow the vehicle. |
| `core.vehicle.missile_m` | How far away the nearest of these missiles is, in metres. |
| `core.vehicle.power_engines`, `core.vehicle.power_shields`, `core.vehicle.power_weapons`, `core.vehicle.power_systems` | The points of power that each of the four has, out of the 8 that it can have. A vehicle without parts has none of them. |
| `core.vehicle.heat` | The heat of the hottest part, from 0 to 1. |
| `core.vehicle.special_ready`, `core.vehicle.countermeasures_ready` | Whether the part of this key can be used now. They are there only when the vehicle has such a part. |
| `core.vehicle.part_count` | How many parts the vehicle has. |
| `core.vehicle.part.0.visible` | Whether there is a part with this number. The numbers go from 0 to one less than the number of parts. |
| `core.vehicle.part.0.name` | The name of the part. |
| `core.vehicle.part.0.works` | Whether the part does its work now. A part that is broken, too hot, switched off or without power does not. |
| `core.vehicle.part.0.on` | Whether the part is switched on. |
| `core.vehicle.part.0.hull`, `core.vehicle.part.0.heat` | How whole the part is and how hot it is, from 0 to 1. A part stops at a heat of 1. |

### Changing one part of the display

The game's own display of a vehicle has parts, and each part is a control of the layout
`data/ui/layouts/vehicle_lines.toml`. A mod can take a part out, move it or put its own control in
its place. The other parts stay as they are. The mod needs only the file `ui/vehicle_lines.toml`.

```toml
# ui/vehicle_lines.toml
override = "vehicle_lines"

# The line about the power is at the left side, and it is red and larger.
[[control]]
tag = "LBL_POWER"
left = 40
top = 300
text_size = 1.5
text_color = "#ff4030"

# The mod shows the hull in its own way.
[[control]]
tag = "LBL_HULL"
remove = true

[[control]]
tag = "LBL_MY_HULL"
kind = "label"
left = 40
top = 330
width = 200
height = 20
bind_text = "core.vehicle.hull"
```

| Control | What it shows |
|---|---|
| `LBL_SPEED` | The speed of the vehicle. |
| `LBL_JOURNEY` | The journey of a ship. While the ship is on its way, this line is there in the place of the speed. |
| `LBL_TRIP` | The journey that the pilot can choose, with its keys. |
| `LBL_SHIELDS` | What is left of the shields. The line is there when one of them is not full. |
| `LBL_HULL` | What is left of the hull. The line is there when the hull is damaged. |
| `LBL_POWER` | How the power is divided, with the keys for it. |
| `LBL_KEYS` | The parts that the player uses with a key, and when they are ready. |
| `LBL_FAULTS` | The parts that do not work or that are nearly too hot, and why. Each of them has a line. |
| `LBL_SQUAD` | What the squad does, with the keys for orders. |
| `LBL_HELM` | What the helmsman does, with the keys for orders. |
| `LBL_MISSILES` | The missiles that follow the vehicle. |
| `LBL_JAMMED` | The line that says that an enemy jams the missile locks of the seat. |
| `LBL_STAMINA` | The stamina of a creature that the player rides. |
| `LBL_DOCK` | The lines above the speed. They are about ports, workshops, tow lines, objects nearby and escape pods. |
| `LBL_MESSAGE` | What the player is told for 6 seconds, such as why a jump was refused, why nobody can enter a vehicle, or what was in a wreck. The lines are above those of `LBL_DOCK`. |
| `LBL_SEAT` | The line about the free seat or the damaged part in front of a character on foot. |
| `LBL_MARKS` | The marks over the picture. They show where the guns point and the names of the ships around. A mod can take them out, but it cannot move them. |

The game writes its lines one below the other in the middle of the screen. A line with nothing to
say takes no room. A part with another `left` or `top` than in the game's file leaves this column.
Its words then begin at this place, in a frame of 800 to 600 in the middle of the screen. `text_size`
and `text_color` work only for a part that has been moved. A size of 1 is the usual size.

A control that the game's file does not have is drawn as in the next section, while the player sits
in a vehicle. When several mods change the same field of a part, the last mod in the load order
decides, and the log names both mods. When a file has a mistake, the log names it and the game leaves
out the changes of this file.

### A vehicle HUD of a mod

A mod can put its own layout in the place of the game's lines about the vehicle. These are the
lines with the speed, the shields, the hull, the power and the parts. The manifest of the mod
says so, and the mod has the file `ui/vehicle_hud.toml`.

```toml
# mod.toml
[mod]
replaces = ["ui.vehicle_hud"]
```

```toml
# ui/vehicle_hud.toml
layout = "vehicle_hud"
frame = [800, 600]

[[control]]
tag = "LBL_NAME"
kind = "label"
left = 20
top = 500
width = 200
height = 20
bind_text = "core.vehicle.name"

# One line for each of the first eight parts.
[[repeat]]
count = 8
step = [0, 20]

[[repeat.control]]
tag = "LBL_PART#"
kind = "label"
left = 600
top = 400
width = 180
height = 18
bind_text = "core.vehicle.part.#.name"
bind_visible = "core.vehicle.part.#.works"
```

The game draws the layout while the player sits in a vehicle. The names of other ships, the marks
of targets, and the lines about seats and docks stay as they are. When the layout has a mistake,
the log names it and the game shows its own lines.

A mod that only adds something leaves out the line `replaces`. The game then draws its own lines
and the layout `ui/vehicle_hud.toml` of the mod. The sample mod `samples/mods/customs` adds a list
of the ships around in this way. When more than one mod has this file, the game draws only the
one of the last mod. A layout for KOTOR's main screen (`ui/mipc28x6.toml`) does not show in a
vehicle, because the main screen is hidden there.

[`UI-LAYOUTS.md`](UI-LAYOUTS.md) describes the format of layouts. The approved test
`vehicle_hud_layout` checks this.

## The crates

| Crate | What it has |
|---|---|
| `vehicle_api` | The typed records, the checked catalogue (`VehicleCatalog`), the gaits of mounts (`mount`), the movement of a craft in one tick (`motion`), paths (`path`) and the test drive (`trial`). It also has the traits that a crate or a mod can implement. These are `HandlingModel`, `PilotModel`, `ChoiceModel`, `TurretPolicy`, `MissileGuide`, `SensorRules`, `DetailPolicy` and `DamageRules`. |
| `vehicle_handling` | The models `hover`, `wheeled`, `walker`, `rail`, `atmosphere` and `space`. |
| `vehicle_ai` | The AI pilots `fighter` and `captain`, and `helm`, which carries out orders. |
| `vehicle_builtin` | The vehicles of kjk as records, and the registration of the models with `EngineBuilder`. |
| `server_port` | The ports of a server and of the space stage, and which of them run. The server and the game make the same port from its name. It also reads the areas of KOTOR for a server that has the files of the games (`docs/SERVER.md`). |
| `content_catalog` | The check of the records of the program and of all mods, and the catalogue of vehicles that is made from them. |
| `game_vehicles` | The models of vehicles and their parts, their riders, the shots of their guns, and the values above (`VehicleDrawingPlugin`). The lines and marks on the screen are a second plugin (`VehicleHudPlugin`). The cameras are a third one, and it is in `kjk_game::vehicle_use` (`VehicleCameraPlugin`). A project can leave out each of them ([`docs/modding-sdk/native/README.md`](modding-sdk/native/README.md)). |
| `vehicle_probes` | The checks `seats`, `hover`, `wheels and legs`, `mounts`, `run over`, `people and vehicles`, `vehicle orders`, `dunes`, `ships`, `ships in air`, `docks`, `forced docks`, `tow lines`, `escape pods`, `a raid`, `ships that are taken`, `ramps`, `baked shapes`, `voyage`, `travel`, `landing`, `duels between ships`, `decks`, `six travellers`, `two universes`, `money between universes`, `jumps between servers`, `new players`, `sleeping players`, `saved universes`, `traffic`, `traffic near a player`, `raids near a player`, `points of interest`, `star systems`, `generated systems`, `ports into areas`, `areas inside of ships`, `ships of the story`, `vehicle guns`, `fair hits`, `shields and armour`, `vehicle events`, `part functions`, `vehicles of mods`, `components of mods`, `space objects`, `seats and ports of factions`, `locked seats`, `scripts and vehicles`, `mods and AI pilots`, `mods and space`, `sensors`, `missiles`, `parts and power`, `vehicle editor`, `limits of records`, `vehicle pilots`, `choices of pilots`, `simple detail`, `quick fights`, `large battles`, `engine parts`, `turrets`, `fixed guns and droids`, `crews and repairs`, `helm`, `squads`, `ship fights`, `space cells`, `vehicle network`, `vehicle crew`, `a crew in a fight`, `docking as a group`, `six pilots`, `far ships`, `unknown ships`, `hosts of unknown ships`, `rooms in ships` and `mod vehicles`. Their only list is `crates/vehicle_probes/src/groups.rs`. |
| `vehicle_fixtures` | The vehicles and the small levels that the checks of several crates use. It is below `sim_probes` and `game` in the order of the crates, and it does not name `vehicle_handling`, `vehicle_ai` or `vehicle_builtin`. A program with checks hands the vehicles of kjk over to it at its start (`vehicle_fixtures::provide`). |

`cargo run --release -p vehicle_probes --example vehicles` runs all groups of `vehicle_probes`, on
several threads, and prints how many seconds each one took. Names after `--` choose some of them, such
as `-- missiles "tow lines"`. The checks with a limit for the time of a tick run alone at the end.
`kjk sim probes` leaves these groups out, and `kjk sim probes --only "tow lines"` still runs one of
them. CI runs all of them in the job `vehicles and space`, but only for a change of a file that they
depend on (`.github/scripts/ci-scope.py`).

The crate `kjk` has the groups `space stage` and `areas of the space stage` of `kjk sim probes`
(`crates/kjk/src/net_host_space_probes.rs`). The approved test `space_stage` expects exactly 14
checks in the first group, so a new check of the space stage goes into the second one. The second
group checks the station beside the stage in a project with a galaxy of its own. It also checks
that the area behind the port of a station starts for a player who stands in the docked ship.

`crates/sim` has the seats (`world/craft_seats.rs`), the stages
(`world/craft_stages.rs`), the guns (`world/craft_guns.rs`), pistols in seats and what people on
foot do about vehicles (`world/craft_minds.rs`), what a shot can meet
(`world/craft_range.rs`), the missiles and their locks (`world/craft_missiles.rs`), the
sensors (`world/craft_sensors.rs`), the parts with their power and heat
(`world/craft_systems.rs`), docking (`world/craft_docks.rs`), ships on the decks of others (`world/craft_decks.rs`), the AI pilots
and the orders for a ship (`world/craft_pilots.rs`), the repairs
(`world/craft_repairs.rs`), the turrets and their gunners (`world/craft_turrets.rs`), the
squads (`world/craft_squads.rs`), the functions of mods for parts and AI pilots
(`world/craft_hooks.rs`, `world/craft_parts.rs`, `world/craft_plans.rs`), the escape pods and wrecks (`world/craft_pods.rs`), the objects in space (`world/craft_objects.rs`), the ship fights that take the place of turret fights
(`world/ship_fight.rs`), the mounts (`world/craft_mounts.rs`) and what a vehicle can
run into (`world/craft_around.rs`). It also has the doorways between docked ships (`universe_docks.rs`), the crews that board each other's ships (`universe_boarding.rs`), the ramps of ships that have landed (`universe_ramps.rs`), the seats inside a ship
(`universe_aboard.rs`) and the rooms and areas that ships get by themselves (`universe_insides.rs`). `docs/SIM.md` describes these two. The ships of the story of a game are in `universe_story_ships.rs`.
`crates/sim/src/universe_space.rs` makes, joins and parts the cells of open space.
`crates/vehicle_api/src/inside.rs` makes the boxes of the rooms from the record.
`crates/game/src/ship_rooms.rs` makes the model of the rooms and works out the light of the lamps.
It also makes the door in front of the rooms of another ship. `crates/game_render/src/doorway_view.rs`
draws what is behind a dock port, and `crates/game/src/doorway_cut.rs` works out which points are seen there.
`crates/game/src/exterior_sun.rs` tells the main shader the windows, the walls and the furniture that
the light of the star meets, and `odyssey_exterior_sun.wesl` works out the light of each point from
them. The groups `light in rooms` and `sunlight in rooms` of `kjk sim probes` check both.
`crates/game/src/ship_inside.rs` draws the room inside of a ship, the people in its seats and what is
outside of its windows. Those people are in the cell of the ship. `Snapshot::with_guests` puts them
into the snapshots of the room for the view. `crates/game/src/vehicle_use.rs` has the keys, the camera and the poses, and
`crates/game/src/joystick.rs` has the joysticks.

## How a vehicle runs

A vehicle is an entity of the kind `Craft`. Its exact state is in
`Snapshot::crafts`. Places are whole steps of 1/16,384 m and rotations are fixed
point numbers, so every computer gets the same result.

Each part that is fitted to a vehicle takes 32 bytes in the snapshot. That is its
own number, the number of its record, its hardpoint, what is left of its points,
its heat, the wait until the next shot or use, whether it is switched on and whether it
got too hot.

`VehicleCatalog::supply` works out which parts have power, and `VehicleCatalog::stats`
works out what the vehicle can do with them. Both need only what is in the snapshot. The
computer of the player who steers therefore predicts an afterburner or a new division of the
power as well as the host does. Only the host charges shields and decides which missiles
chaff leads astray.

In each tick the seats come first, then the controls, then the handling model.
Everything that is attached to the vehicle moves last. A character in a seat does
not move by itself. The simulation puts it where the seat is.

A handling model gets the length of the tick and may not assume 8 ms. The checks
`a bike handles the same with long ticks` and `a ship handles the same with long
ticks` compare test drives with ticks of 8 ms and 32 ms. No number may differ by
more than 3%.

A mount is not a `Craft`. It stays a creature and keeps its own movement, so it walks
on the ground, stops at walls and falls as any creature does. The stage of the seats
gives it a `CraftBody` and `Seats`, and the stage of the vehicles copies its place and
speed into them after it has moved. Seats, riders, the camera and the network
therefore treat it like a vehicle. `CraftBody::model` has its gait and its stamina.

A mount goes to another area with its riders (`world::craft_mounts::Ride`). In a universe with
several cells it changes the cell as every other creature does. An install makes it anew from its
template, as it does with the companions. In both cases the riders are in their seats before the
first tick in the new area.

`CraftBody::rails` says how the path of a vehicle lies in the cell in which the vehicle is. The
simulation changes it together with the place of the vehicle, whenever a vehicle changes its cell.

`CraftBody` does not have the number of its handling model. It has the number of its tuning record,
and the catalogue knows the model of each tuning.

A character that enters or leaves is in the seat already. `SeatState::busy_ms` counts the time
down, and `SeatState::leaving` has the number of the exit. The simulation keeps the character at the
seat for that time. `crates/game_vehicles/src/riders.rs` draws the way between the ground and the
seat, and holds the hands and the feet to their places. The check `riders` of `kjk sim probes` lets a
player get on a bike and off it, and it measures each step of the drawn way. The check `hands and
feet` measures how close a hand and a foot come to a place (`crates/game/src/limbs.rs`).

The group `vehicle systems` of `kjk sim probes` builds every system that draws vehicles, ships and
space, with the renderer of the game and without a window. A system that asks for the same data twice
compiles, but the game stops with the error B0002 when it starts. This group finds such a system. The
code is in `crates/game/src/system_probes.rs`.

A shot is not an entity. `Snapshot::shots` has where it started, its speed and the
time, and every computer works out where it is from these three. Only the host takes
hull points away.

A player sees the other ships as they were some time ago. The host therefore looks up
where everybody was at that time when it tests the shots of that player
(`CraftShot::lag_ms`). The rule `sabers.lag.rewind_ms` says how far it goes back at most. In the
check `two pilots with 250 ms of delay fight fairly` the pilots saw 269 hits, and the
host counted the same 269.

A guided missile is an entity of the kind `Craft` with the component `CraftMissile`.
Only the host moves it, and the other computers show it like a ship of somebody else.
The lock of a seat is in `SeatState::lock`. The host tests it against the place where
the player saw the target.

The list of the ships that the sensors know is in `Snapshot::contacts`. It is a part
that only the host has. The host saves it, but it does not send it.

An object in space is an entity of the kind `Craft` too, with the component `SpaceObject` and without
seats and engines. Only the host decides who uses it and when it disappears. The rule
`vehicles.orders.looks_ticks` says in how many ticks it looks once.

An AI pilot decides only on the host, and not in every tick. The rule `vehicles.pilots.plan_ticks`
says in how many ticks it decides once. It moves the same
controls that a player has, so it cannot turn faster than the ship can. It knows
the place, the speed and the change of speed of its target from its last look. A
target that changes its turn often is thus harder to hit than one in a steady turn.

A ship and its inside are two cells. The cell of the inside is attached to the ship
and moves with it. A doorway between two docked ships is a portal between their
insides, and it is open only while the ship is in its place at the port. The
character of a player who sits in a seat is in the cell in which the ship flies,
because the ship's controls are there.

The universe makes the cell of the inside by itself when the record of the ship describes the
room (`universe_insides.rs`). The game of a player in this room draws the walls and the
windows of the record (`ship_inside.rs` in `game`). It also has the snapshots of the cell in
which the ship flies. From these it draws the other ships and their shots, and it turns the
sky and the light of the star in each frame as the ship turns. The people who sit in the seats
of the own ship are in the other cell, and the game shows them in the room too. Whoever looks
through the camera `cockpit` sees the people in the room in the same way
(`crates/game/src/ship_inside.rs`).

The frame of the cell says how strong the gravity is and whether people feel the flight
(`CellFrame::forces`). After each tick the universe compares how fast the ship was before and
after it, and writes the result into the frame (`anchor::note_forces`). A cell inside of a cell
adds what the outer one feels. `CellPhysics::pull_on_people` turns this into one more
acceleration for the movement step of a character. The frames are saved and sent, so the
computer of a player predicts the own character with the same pull. The checks are in the group
`rooms in ships` of `kjk sim probes`.

A cell can have at most four others around it (`MOST_FRAMES_ABOVE`). A fighter in the hangar of a
ship needs three. A ship cannot fly into another one when its own inside would lie deeper.

When the inside is an area of the game, the universe asks the host for it
(`Universe::wanted_modules`), as it does for players who go to another area. Then it attaches
the cell of the area to the ship. The cells of the other areas of the ship are attached to
the first one. The origin of an area is not the middle of the ship. `VehicleDef::seen_inside` says
where the ship is for somebody in the area, and `VehicleDef::body_of_inside` says where the area is
for everybody outside. The checks are the group `areas inside of ships` of `kjk sim probes`.

The areas go along when the ship flies to another universe of a server (`docs/NET.md`, "Areas inside
of ships").

The computer of the player who steers predicts the vehicle, so the controls
answer at once. The host sends the exact state, and the prediction starts again
from it. The check group `vehicle network` measures how far both are apart. The
limit is 25 cm.

| Vehicle | Delay there and back | Loss | Rides over 25 cm | Worst ride |
|---|---|---|---|---|
| Speeder bike | 250 ms | 8%, single packets | 0 of 96 | 0.00 m |
| Speeder bike | 250 ms | 8%, two packets in a row | 11 of 96 | 0.94 m |
| Courier | 150 ms | 5%, single packets | 0 of 16 | 0.00 m |
| Courier | 150 ms | 5%, two packets in a row | 3 of 16 | 0.65 m |
| Courier | 250 ms | 8%, single packets | 0 of 16 | 0.00 m |
| Courier | 250 ms | 8%, two packets in a row | 5 of 16 | 2.97 m |

When several packets in a row are lost, the driver's commands reach the host too
late and the host repeats the last one. A driver's clock therefore runs further
ahead of the host than that of a character on foot. Its reserve is 6 network frames
instead of 3, and it may be up to 62 ticks ahead. A ship is further off than a bike
after the same loss, because it is about four times as fast.

The check `voyage` flies a ship to a station that turns, docks, walks through the
airlock both ways, flies on and fires, and moves the origin of the cell twice. After that
a player drives a vehicle of each other handling model for 10 seconds. The
workflow `sim-determinism` makes this run on Linux with an x86-64 and an ARM
processor, on macOS and on Windows, and it compares the hash of every second.

The check `vehicle crew` is a whole session with a host and two players. Their
packets take 250 ms there and back, and 8% of them are lost. One player flies the
ship to a station and docks. The other one stands up, walks about inside of the ship
and goes through the airlock into the station. The game is saved and loaded, the
ship leaves, and the two fight an enemy ship. Both players see only what the host
sent them. Every snapshot that their computers rebuild has to be the same as the
host's world. The clients of this check do not predict anything, so it does not
measure corrections. The check has no picture either.

### Far from the middle of an area

A 32 bit number for a place that is 50 km away has steps of 4 mm. A ship at such a
place would tremble in the picture. The game therefore draws everything from an
origin near the camera (`RenderOrigin`). The origin follows when the camera is more
than 4 km away from it. The places of ships, and of the camera behind them, are
subtracted from it with all their digits. The check `a ship far away does not
tremble` of the group `vehicle keys` measures this.

### Ships that are far away

The camera sees about 20 km far, and a cell of open space can be larger than that. The game therefore
draws a far ship in one of three ways (`crates/game/src/space_bodies.rs`).

- Up to 18 km from the camera the model of the ship is at its real place.
- Behind that, the model comes closer to the camera and shrinks by the same factor. The ship looks as
  large as at its real distance. Its engine trails are not drawn any more.
- A ship that is less than about 6 pixels long on a screen with 1,080 lines has no model. It is a box with
  the size of the ship and with the light of the star on it, and when it is even smaller it is a point of
  light. The crate `game_space` draws both in the same way as the planets.

A station that is in another part of the star system is a point of light too. It becomes a model when it is
in the same cell as the camera.

### Many ships in one battle

A battle can have more ships than the simulation can work out in full. In a cell with
very many vehicles, some of them therefore have simple detail. The rule `vehicles.detail.crafts` says
how many vehicles of a cell can have full detail. The vehicles of the
players keep it. So do their targets, and all ships that attack them. After
these the ships near a player keep full detail, the nearest first, until so many
vehicles have it. The rule `vehicles.detail.near_m` says how near these ships are.

A ship with simple detail differs from the others in three ways.

- Its AI pilot and its gunners move the controls only once in several ticks. The rule
  `vehicles.detail.steer_ticks` sets this number.
- Its guns fire several shots as one, and they need as many times the usual time for it. The rule
  `vehicles.detail.volley` sets this number. The damage stays the same.
- A shot meets it as a stretched sphere instead of its boxes. Such a hit damages the
  shield and the hull, but no parts.

The simulation chooses these ships anew in every tick, and no saved game contains the
choice. A project can change these rules, for example to a lower `vehicles.detail.crafts` for a small
server. [`docs/EXPERIMENTS.md`](EXPERIMENTS.md#e9-300-ships-on-a-small-server) has a command that measures
how long a tick takes with many ships. A Rust
crate can choose the ships in another way with the trait `DetailPolicy`, and a mod with a WASM module
can do it with `[space.detail]`.

Four shortcuts make a battle faster and do not change what happens in it. The check
`large battles` compares each of them with the slow way.

- In every tick, each ship looks for others that it could run into. The hulls of all ships
  are sorted along one axis for this, so a ship tests only the ones that are close to it on
  that axis (`world/craft_hulls.rs`).
- The AI pilots, the gunners and the turrets need to know what the parts of each ship can
  do. The simulation keeps this from tick to tick, and works it out again for a ship whose
  parts have changed (`world/craft_fittings.rs`).
- The missiles that follow a ship are in a sorted list, so a pilot finds the nearest one
  behind the ship without a look at all others.
- The ships and the characters that a shot can hit are sorted along one axis too. Each of them has
  a box around its way in the tick, and a shot gets the exact test only with those whose box it
  touches (`world/craft_range.rs`).

Shots and sensors do not use a grid, because a grid would not make them faster. In a battle of 300
ships in a cube with sides of 3 km, a shot looks at about 10 to 20 ships of the sorted list. It
compares six numbers with each of them, and fewer than one shot in ten gets an exact test. A grid
would have to be filled anew in every tick, and each shot would have to look up at least one of its
squares.

The sensors of the ships of kjk reach 4 to 12 km. A battle is smaller than that, so a grid would find
every ship of the battle for every other one. A tenth of the ships looks around in each tick. With 300
ships this is 9,000 distances in a tick.

### Drawing targets in space

The game should be this fast in space. The scene for it has 64 ships, a station that is 5 km away, a planet
seen from its orbit, and the inside of one ship.

| Computer | Picture and frame rate | Time of the graphics card | Draw calls | Video memory |
|---|---|---|---|---|
| Potato | 1280 x 800 with 40 frames in a second | under 22 ms | 1,500 | 1.5 GB |
| Standard | 1920 x 1080 with 60 frames in a second | under 14 ms | 3,000 | 3 GB |
| High | 2560 x 1440 with 120 frames in a second | under 7 ms | 6,000 | 5 GB |

`kjk play --stage fleet:grand_ammar` shows this scene. The name behind the colon is a body, as with `sky:`,
and the two numbers behind it mean the same. The body is ahead of the courier. A third number is how many
ships are there beside the courier. It is 63 without the number and at most 290. Nobody flies these ships.

These commands measure the scene from the cockpit and from outside, and they compare it with the targets.
None of them has been run yet, so the numbers in the table are only what the design asks for.

```
kjk bench --preset space-potato --label space
kjk bench --preset space-standard --label space
kjk bench --preset space-high --label space
```

This command saves two pictures of the scene and ends.

```
kjk play --stage fleet:grand_ammar@2 --headless --cmds "seat pilot; wait 1s; seat camera cockpit; ui look to 0 0; wait 5s; screenshot cockpit; camera -120 0 30 0 -3 70; wait 1s; screenshot fleet; quit"
```

### Many ships in one star system

Ships in open space fly in cells that the universe makes by itself
(`Universe::set_space_lives`). Two groups of ships that come close to each
other get into one cell (`space.cells.merge_m`). A group that has been far away from the others
(`space.cells.split_m`) for some time (`space.cells.split_after_ms`) gets a cell of its own. For a
large ship or a station both distances are larger (`space.cells.big_merge_m` and
`space.cells.big_split_m`), so that it does not appear too late. A ship counts as large by the rule
`space.cells.big_m`. The origin of a cell moves along with its
ships. A cell that no player needs is stored, and it comes back when a ship comes
close. The section "Cells in Open Space" of [`RULEBOOK.md`](RULEBOOK.md) has the numbers. The host can
keep the cell of a ship active with the order `HostOrder::KeepActive`.

A client gets the cell of another group before the two groups come into one cell. When more groups
come close to a player than the client can get cells for, it gets the cells of the closest groups
(`Universe::coming_cells`).

A host has to turn this on. The server does it for its universes, and the game does it for
a campaign with flights (`game::campaign_host`). KOTOR and TSL without flights never do.

The check `space cells` covers each of these steps in the simulation. The check `six
pilots` is a session with six players who meet, part and meet again. Their packets
take 250 ms there and back, and 5% of them are lost. No ship is drawn more than 26 mm
beside its way when its cell changes.

A record is saved and sent as a 64 bit number that is made from its ID. Two
records whose IDs give the same number are refused when the game loads.
