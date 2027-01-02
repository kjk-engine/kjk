# Vehicles in the scripts of KOTOR mods

A mod for KOTOR 1 or KOTOR 2 can use vehicles and ships in its NWScript files. kjk adds 59
functions for this. They create and remove vehicles, read them, give orders to AI pilots, put
characters into seats, and send ships to other places. The records of a vehicle can also name
scripts that run when something happens to it.

Scripts in Rhai have functions of the same kind ([`tier2-spec.md`](tier2-spec.md), section
"Vehicles"). Use Rhai for new content, and NWScript when the mod already has scripts for the games.

## A first script

The functions come with one line at the top of the script.

```c
#include "kjk_vehicles"

// A patrol ship comes and attacks the ship of the player.
void main()
{
    object oShip = GetVehicle(GetFirstPC());
    vector vAhead = GetPosition(oShip) + Vector(800.0, 0.0, 100.0);
    object oPatrol = CreateVehicle(
        "kjk.vehicles:vehicle/courier",
        Location(vAhead, 180.0),
        "kjk.vehicles:pilot/patrol",
        STANDARD_FACTION_HOSTILE_1);
    SetPilotOrder(oPatrol, PILOT_ORDER_ATTACK, oShip);
}
```

- The file `kjk_vehicles.nss` does not exist in the mod. It is a part of kjk. When a mod has a file
  with this name, kjk does not read it.
- The mod ships its scripts as `.nss` files, and kjk compiles them when it loads the profile
  ([`tier1-spec.md`](tier1-spec.md), section 8). Compilers that were made for the games do not know
  these functions.
- A compiled script with these functions runs only in kjk. The game itself cannot run it.
- The same script works for both games.
- kjk Studio completes the names of the functions and shows what each one does, as soon as the
  script has the line with `#include`.

## How the functions work

A vehicle, a ship or an object in space is an `object`, as a creature or a door is. `GetPosition`,
`GetFacing`, `GetLocation`, `GetDistanceBetween` and `GetIsObjectValid` work with it.

Names of records are written in full, for example `kjk.vehicles:vehicle/speeder_bike`. Seats and
hardpoints have the names that the record of the vehicle gives them, for example `pilot` or
`shield`.

A function that changes something does its work at the end of the same step. A step takes 8
milliseconds. The functions that read see the change in the next step. A script that wants to read
a vehicle that it has just created does so in a `DelayCommand`. It can give orders to the new
vehicle at once.

A change that is not possible does not happen, and the script goes on. The log of the scripts then
has a line that says why, for example `vehicle 214: seat refused. There is no such seat, or it is
not free.` The command `kjk try-script` prints this log ([`docs/SCRIPTS.md`](../SCRIPTS.md)).

A script can create at most 8 vehicles and 16 objects in one step.

### Scripts inside a ship

A ship with rooms has an area of its own for them. A script that runs in one of these rooms can read
and command the ship around it. `GetVehicle` gives that ship. The script does not see the other
vehicles outside, and `GetPosition` has no answer for the ship.

### Scripts in space

Scripts also run in open space, where there is no module of the game. `GetArea` gives an area with
the tag `space` there. It has no waypoints, no doors and no creatures of a module.

## The functions

`GetVehicle()` and all other functions with one vehicle use `OBJECT_SELF` when the script names
nothing.

### Finding vehicles

| Function | Result |
|---|---|
| `GetVehicle(oCharacter)` | The vehicle in which the character sits, or the ship in whose rooms it walks. |
| `GetIsVehicle(oObject)` | Whether the object is a vehicle, a ship or an object in space. |
| `GetIsSpaceObject(oObject)` | Whether it is an object in space that nobody flies. |
| `GetFirstVehicle()`, `GetNextVehicle()` | One vehicle of the area after the other. |
| `GetVehicleRecord(oVehicle)` | The name of its record. |

### Reading a vehicle

| Function | Result |
|---|---|
| `GetVehicleCargo(oVehicle)` | The mass of the cargo in kilograms. |
| `GetVehicleHull(oVehicle)`, `GetMaxVehicleHull(oVehicle)` | The points of the hull, and those of a whole hull. |
| `GetVehicleShield(oVehicle, nSide)`, `GetMaxVehicleShield(oVehicle)` | The points of the shield on one side, and those of a full shield. The sides are `VEHICLE_SIDE_FRONT`, `VEHICLE_SIDE_REAR`, `VEHICLE_SIDE_LEFT` and `VEHICLE_SIDE_RIGHT`. |
| `GetVehicleSpeed(oVehicle)` | The speed in metres per second. |
| `GetIsVehicleDisabled(oVehicle)` | Whether the vehicle is out of action. |
| `GetIsVehicleOnGround(oVehicle)` | Whether it stands on the ground. |
| `GetIsVehicleDocked(oVehicle)` | Whether it is at a docking port. |
| `GetIsVehicleParty(oVehicle)` | Whether it is on the side of the party. |
| `GetVehicleFaction(oVehicle)` | The faction of its pilot or crew. `VEHICLE_FACTION_PARTY` stands for the party. `VEHICLE_FACTION_NONE` means that nobody is in it. |
| `GetVehicleDriver(oVehicle)` | The character who steers it. An AI pilot is no character. |
| `GetVehicleTarget(oVehicle)` | The vehicle that its AI pilot attacks. |
| `GetVehicleSeat(oCharacter)` | The name of the seat in which a character sits. |
| `GetVehicleOccupant(oVehicle, sSeat)` | The character in a seat. |
| `GetIsVehicleSeatLocked(oVehicle, sSeat)` | Whether nobody can enter the seat. |
| `GetVehiclePart(oVehicle, sHardpoint)` | The record of the part in a hardpoint. |
| `GetVehiclePartIntegrity(oVehicle, sHardpoint)` | How whole that part is, from 0 to 1000. |
| `GetIsVehiclePartWorking(oVehicle, sHardpoint)` | Whether that part works. |
| `GetVehicleContact(oVehicle, oOther)` | What the sensors of the vehicle know of another one. It is `VEHICLE_CONTACT_NONE`, `VEHICLE_CONTACT_DETECTED`, `VEHICLE_CONTACT_IDENTIFIED` or `VEHICLE_CONTACT_SCANNED`. |

### Creating and changing vehicles

| Function | What it does |
|---|---|
| `CreateVehicle(sVehicle, lWhere, sPilot, nFaction)` | Creates a vehicle. In an area its middle stands over the location, and it stands on the ground there. Without `sPilot` nobody is in it. Without `nFaction` the pilot fights for the party. |
| `CreateSpaceObject(sObject, lWhere, fSeconds)` | Creates an object in space, which stays for `fSeconds`. With 0.0 the record says how long it stays. |
| `RemoveVehicle(oVehicle)` | Takes away a vehicle or an object that a script created. Nobody may be in it. |
| `ChangeVehicleHull(oVehicle, nPoints)` | Gives the hull points back. A number below 0 takes them away. |
| `SetVehiclePartIntegrity(oVehicle, sHardpoint, nIntegrity)` | Damages or repairs a part. A whole part has 1000. |
| `SetVehiclePartOn(oVehicle, sHardpoint, bOn)` | Switches a part on or off. |
| `SetVehiclePart(oVehicle, sHardpoint, sPart)` | Puts a new part into a hardpoint. With `""` the hardpoint is empty. |
| `SetVehicleCargo(oVehicle, nKilograms)` | The cargo of the vehicle has this mass from now on, from 0 to 16,000,000 kg. A heavier vehicle speeds up and brakes more slowly. |
| `SetVehicleSeatLocked(oVehicle, sSeat, bLocked)` | Locks a seat, or unlocks it. Nobody can enter a locked seat. Whoever sits there stays. |
| `ChangeVehicleStat(oVehicle, sStat, nThousandths, fSeconds, nKey)` | Makes a number of the vehicle higher or lower for some time. 500 makes it one and a half times as large, and -500 half as large. The names of the numbers are in [`tier2-spec.md`](tier2-spec.md), section "Vehicles". |

### Crew members without a body

A seat with guns or with the channel `repair` can have a crew member without a body, who works
while nobody sits there. A large ship does not need a character for each of its turrets then.

| Function | What it does |
|---|---|
| `SetCrewSkill(oVehicle, sSeat, nSkill)` | Says how good this crew member is, from 0 to 255. It counts like Dexterity modifier and Awareness for one who fires guns, and like Repair for one who repairs. A seat without such a crew member gets one. -1 stands for what the record of the seat says. |
| `SetVehicleGunner(oVehicle, sSeat, sGunner)` | Says who fires the guns of the seat while no player does. `sGunner` is a record of the kind `gunner`, for example `"kjk.vehicles:gunner/veteran"`. With `""` it is what the record of the seat says. A seat without a crew member gets one. |
| `GetCrewSkill(oVehicle, sSeat)` | How good this crew member is. It is -1 when the seat has none. |

### Screens of mods

| Function | What it does |
|---|---|
| `OpenModScreen(oPlayer, sScreen, oAbout)` | The player of the character `oPlayer` sees the screen `sScreen` of a mod, for example `"my-mod:market"`. The mod gets `oAbout` with everything that the player does there. Without it this is the object that runs the script, such as a computer. |
| `CloseModScreen(oPlayer)` | Closes the screen of a mod that this player has open. |

`screens.md` describes how a mod makes a screen.

### AI pilots

| Function | What it does |
|---|---|
| `SetVehiclePilot(oVehicle, sPilot, nFaction)` | Gives the vehicle an AI pilot. With `""` it has none. |
| `SetPilotOrder(oVehicle, nOrder, oTarget)` | Gives the AI pilot an order. |
| `SetPilotOrderAtLocation(oVehicle, nOrder, lWhere)` | Sends the AI pilot to a place, with `PILOT_ORDER_GO`, `PILOT_ORDER_HOLD` or `PILOT_ORDER_THEN`. |

| Order | What the AI pilot does |
|---|---|
| `PILOT_ORDER_FREE` | It attacks the enemies that it finds. |
| `PILOT_ORDER_FOLLOW` | It keeps its place beside the target and attacks nobody. |
| `PILOT_ORDER_ATTACK` | It attacks the target and nobody else. |
| `PILOT_ORDER_HOLD` | It stays at its place and attacks nobody. |
| `PILOT_ORDER_GO` | It goes to a place, and attacks the enemies that it finds on its way. |
| `PILOT_ORDER_THEN` | It goes to a place after the places that it was sent to before. |

A vehicle can fly to several places, one after the other. Send it to the first place with
`PILOT_ORDER_GO` or `PILOT_ORDER_HOLD`. Then call `SetPilotOrderAtLocation` once with
`PILOT_ORDER_THEN` for each other place. After `PILOT_ORDER_HOLD` it attacks nobody on its way. At
most 32 places can wait. Any other order ends the route.

```c
#include "kjk_vehicles"

// A patrol ship comes and flies to three places, one after the other.
void main()
{
    object oPatrol = CreateVehicle(
        "kjk.vehicles:vehicle/courier",
        GetLocation(GetWaypointByTag("patrol_3")),
        "kjk.vehicles:pilot/patrol",
        STANDARD_FACTION_HOSTILE_1);
    SetPilotOrderAtLocation(oPatrol, PILOT_ORDER_GO, GetLocation(GetWaypointByTag("patrol_1")));
    SetPilotOrderAtLocation(oPatrol, PILOT_ORDER_THEN, GetLocation(GetWaypointByTag("patrol_2")));
    SetPilotOrderAtLocation(oPatrol, PILOT_ORDER_THEN, GetLocation(GetWaypointByTag("patrol_3")));
}
```

### Seats and docking

| Function | What it does |
|---|---|
| `EnterVehicleSeat(oVehicle, sSeat, oCharacter)` | Puts a character into a seat at once. Without a name it is the first free seat. A locked seat stays empty. The check of a seat is not asked. |
| `LeaveVehicle(oCharacter)` | Lets a character out of its seat at once. In a ship with rooms the character stands beside its seat in the next tick. |
| `ActionEnterSeat(oVehicle, sSeat, bRun)` | An action. The character walks to the vehicle and sits down. When the seat has a check, its script is asked first (`docs/VEHICLES.md`, section "Locked seats and checks"). |
| `ActionLeaveVehicle()` | An action. The character gets out of its seat. |
| `RequestDock(oVehicle)`, `RequestUndock(oVehicle)` | The vehicle docks at the port within its reach, or leaves its port. |

The two actions wait in the queue of the character, as the actions of the games do. Give them to
another character with `AssignCommand`. A character who finds no way to the vehicle gives up, and
its next action begins. These functions do not work for the seats of a ship with rooms, because
characters walk to those seats inside the ship.

### Journeys of ships

| Function | Result or what it does |
|---|---|
| `GetCurrentSystem(oWhat)` | The record of the star system in which a ship or a character is. |
| `GetCurrentPlace(oWhat)` | The record of the planet, the station or the point of interest near it. |
| `GetShipJourney(oShip)` | What the ship does. It is `JOURNEY_NONE`, `JOURNEY_CHARGES`, `JOURNEY_CRUISES`, `JOURNEY_JUMPS`, `JOURNEY_LANDS` or `JOURNEY_RISES`. |
| `GetShipJourneyGoal(oShip)` | The record of the place to which the ship is on its way. |
| `JumpToSystem(oShip, sSystem)` | The ship jumps to another star system. |
| `CruiseToPlace(oShip, sPlace)` | The ship flies fast to a place in the same star system. |
| `LandShip(oShip, sSite)` | The ship lands in an area. |
| `LaunchShip(oShip)` | The ship takes off from an area. |
| `StopShipJourney(oShip)` | The ship stops charging its drive, or it ends its fast flight. |

A journey follows the same rules as one that a pilot starts. A ship without a jump drive cannot
jump, for example. The records of places are explained in [`STAR-SYSTEMS.md`](../STAR-SYSTEMS.md).
The journeys need a game with travel. That is a server, a session with several places in space, the
space stage of `kjk play`, or a campaign with flights, also for one player. A mod turns flights on
with `flight = true` under `[space]` in its `mod.toml` ([`STAR-SYSTEMS.md`](../STAR-SYSTEMS.md),
section "Flights in a campaign"). In every other game the functions do nothing, and the log says so.

## Scripts for the events of a vehicle

The record of a vehicle names its scripts in the field `scripts`. The record of an object in space
has the same field.

```toml
schema = 1
record = "kjk.vehicles:vehicle/courier"

[fields.scripts]
entered = "my_entered"
disabled = "my_disabled"
```

| Event | When the script runs | What the functions of the games give in it |
|---|---|---|
| `entered` | A character took a seat. | `GetEnteringObject` gives the character. |
| `left` | A character left a seat. | `GetExitingObject` gives the character. |
| `damaged` | Another vehicle hit it. | `GetLastDamager` and `GetLastAttacker` give that vehicle. `GetTotalDamageDealt` gives the points that the shield and the hull lost together. |
| `disabled` | It went out of action. | `GetLastKiller` gives the vehicle that did it. |
| `destroyed` | It broke up or disappeared. | `GetLastKiller` gives the vehicle that did it. |
| `docked` | It docked, or another vehicle docked at it. | `GetEnteringObject` gives the other vehicle. |
| `undocked` | It parted from another vehicle. | `GetExitingObject` gives the other vehicle. |
| `used` | A ship used the object. Only objects in space have this event. | `GetLastUsedBy` gives the ship. |

- An object in space has the events `used`, `damaged`, `destroyed`, `docked` and `undocked`. A
  vehicle has all events but `used`.
- The name of a script has 1 to 16 letters, digits and underscores. It has no `.ncs` at its end.
- The script runs in the step after the event, and `OBJECT_SELF` is the vehicle.
- A `destroyed` script runs when the vehicle is no longer there. `GetIsObjectValid(OBJECT_SELF)`
  is `FALSE` in it, and it cannot read the place or anything else of the vehicle. Use `disabled`
  for something that happens at the place of the vehicle.
- A script does not run when its vehicle has moved to another part of space before the next step.
  This can happen when a ship ends a fast flight.

This script gives the party a reward for each ship that it puts out of action.

```c
#include "kjk_vehicles"

void main()
{
    if (GetIsVehicleParty(GetLastKiller()))
        GiveGoldToCreature(GetFirstPC(), 200);
}
```

## Working together with other mods

Scripts in Rhai and modules hear what an NWScript did. An event about a vehicle that a script
created has `NWScript` as its `mod`. When a change that a script asked for is refused, no event is
sent. Only the log of the scripts has it.

All NWScript files of a game count as one mod. `RemoveVehicle` therefore also removes the vehicle of
another mod's script. It does not remove a vehicle that Rhai or a module created.
