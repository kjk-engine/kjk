// kjk_vehicles
//
// The functions that kjk adds to NWScript for vehicles, for ships in space, for the journeys of
// ships and for the screens of mods. A script gets them with this line:
//
//     #include "kjk_vehicles"
//
// They are part of kjk itself. kjk compiles a script with this line, and a compiler that was
// made for the games cannot. A compiled script with these functions runs only in kjk.
//
// Vehicles, ships and objects in space are objects like creatures and doors. GetPosition,
// GetFacing, GetLocation, GetDistanceBetween and GetIsObjectValid work with them too.
//
// Names of records are written in full, for example "kjk.vehicles:vehicle/speeder_bike".
// A function that changes something does it at the end of the scripts of the same step, and the
// functions that read see it in the next step. What is not possible does not happen, and the
// log of the scripts says why.

// The shields of a vehicle. A vehicle with two shields has none on its left and its right.
int VEHICLE_SIDE_FRONT = 0;
int VEHICLE_SIDE_REAR = 1;
int VEHICLE_SIDE_LEFT = 2;
int VEHICLE_SIDE_RIGHT = 3;

// What an AI pilot does.
// It attacks the enemies that it finds.
int PILOT_ORDER_FREE = 0;
// It keeps its place beside the target and attacks nobody.
int PILOT_ORDER_FOLLOW = 1;
// It attacks the target and nobody else.
int PILOT_ORDER_ATTACK = 2;
// It goes to a place, stays there and attacks nobody.
int PILOT_ORDER_HOLD = 3;
// It goes to a place, and it attacks the enemies that it finds on its way.
int PILOT_ORDER_GO = 4;
// It goes to a place after the places that it was sent to before.
int PILOT_ORDER_THEN = 5;

// What the sensors of a vehicle know of another one.
int VEHICLE_CONTACT_NONE = 0;
// They know that something is there.
int VEHICLE_CONTACT_DETECTED = 1;
// They know what it is.
int VEHICLE_CONTACT_IDENTIFIED = 2;
// They know what is in it.
int VEHICLE_CONTACT_SCANNED = 3;

// What a ship does on its way to another place.
int JOURNEY_NONE = 0;
// It charges its drive for a fast flight, a jump, a landing or a launch.
int JOURNEY_CHARGES = 1;
// It flies fast through its star system.
int JOURNEY_CRUISES = 2;
// It is in a jump between two star systems.
int JOURNEY_JUMPS = 3;
// It flies down to an area.
int JOURNEY_LANDS = 4;
// It comes up from an area.
int JOURNEY_RISES = 5;

// The faction of a pilot who fights for the party. The other numbers are the factions of the
// games, such as STANDARD_FACTION_HOSTILE_1.
int VEHICLE_FACTION_PARTY = -1;
// What GetVehicleFaction gives for a vehicle that nobody is in.
int VEHICLE_FACTION_NONE = -2;

// The vehicle in which oCharacter sits. For a character that walks inside a ship it is that
// ship. Otherwise it is OBJECT_INVALID.
object GetVehicle(object oCharacter = OBJECT_SELF);

// Whether oObject is a vehicle, a ship or an object in space.
int GetIsVehicle(object oObject = OBJECT_SELF);

// Whether oObject is an object in space that nobody flies, such as a cargo capsule.
int GetIsSpaceObject(object oObject = OBJECT_SELF);

// The first vehicle of the area, or of this part of space. OBJECT_INVALID when there is none.
object GetFirstVehicle();

// The next vehicle after the one that GetFirstVehicle or GetNextVehicle gave last.
object GetNextVehicle();

// The name of the record of oVehicle, for example "kjk.vehicles:vehicle/courier".
string GetVehicleRecord(object oVehicle = OBJECT_SELF);

// The points that the hull of oVehicle has left.
int GetVehicleHull(object oVehicle = OBJECT_SELF);

// The points of a whole hull. It is 0 for a vehicle that nothing can damage.
int GetMaxVehicleHull(object oVehicle = OBJECT_SELF);

// The points of the shield on one side of oVehicle (VEHICLE_SIDE_...).
int GetVehicleShield(object oVehicle = OBJECT_SELF, int nSide = 0);

// The points of a full shield on one side.
int GetMaxVehicleShield(object oVehicle = OBJECT_SELF);

// How fast oVehicle moves, in metres per second.
float GetVehicleSpeed(object oVehicle = OBJECT_SELF);

// Whether oVehicle is out of action.
int GetIsVehicleDisabled(object oVehicle = OBJECT_SELF);

// Whether oVehicle stands on the ground.
int GetIsVehicleOnGround(object oVehicle = OBJECT_SELF);

// Whether oVehicle is at a docking port of another one.
int GetIsVehicleDocked(object oVehicle = OBJECT_SELF);

// Whether oVehicle is on the side of the party.
int GetIsVehicleParty(object oVehicle = OBJECT_SELF);

// The faction of the AI pilot or of the crew of oVehicle. It is VEHICLE_FACTION_PARTY for the
// party and VEHICLE_FACTION_NONE when nobody is in it.
int GetVehicleFaction(object oVehicle = OBJECT_SELF);

// The character who steers oVehicle. An AI pilot is no character, so it gives OBJECT_INVALID.
object GetVehicleDriver(object oVehicle = OBJECT_SELF);

// The vehicle that the AI pilot of oVehicle attacks.
object GetVehicleTarget(object oVehicle = OBJECT_SELF);

// The name of the seat in which oCharacter sits, for example "pilot". Without one it is "".
string GetVehicleSeat(object oCharacter = OBJECT_SELF);

// The character in the seat sSeat of oVehicle.
object GetVehicleOccupant(object oVehicle, string sSeat);

// The record of the part in the hardpoint sHardpoint of oVehicle. It is "" when nothing is there.
string GetVehiclePart(object oVehicle, string sHardpoint);

// How whole the part in a hardpoint is, from 0 to 1000. Below 500 it works worse, and at 0 it
// does not work.
int GetVehiclePartIntegrity(object oVehicle, string sHardpoint);

// Whether the part in a hardpoint works. It must be switched on, whole enough, cool enough and
// have power.
int GetIsVehiclePartWorking(object oVehicle, string sHardpoint);

// What the sensors of oVehicle know of oOther (VEHICLE_CONTACT_...).
int GetVehicleContact(object oVehicle, object oOther);

// Creates a vehicle. sVehicle is the record of a vehicle or of a loadout. sPilot is the record of
// an AI pilot, and without one nobody is in the vehicle. nFaction says for whom the pilot fights.
// The object can be used for orders at once, and it can be read in the next step. When there is
// no room for the vehicle, the object stays invalid.
object CreateVehicle(string sVehicle, location lWhere, string sPilot = "", int nFaction = -1);

// Creates an object in space. It stays for fSeconds. With 0.0 it stays for as long as its record
// says.
object CreateSpaceObject(string sObject, location lWhere, float fSeconds = 0.0);

// Takes away a vehicle or an object that a script created. Nobody may be in it.
void RemoveVehicle(object oVehicle);

// Gives the hull nPoints back. A number below 0 takes them away.
void ChangeVehicleHull(object oVehicle, int nPoints);

// Sets how whole the part in a hardpoint is, from 0 to 1000.
void SetVehiclePartIntegrity(object oVehicle, string sHardpoint, int nIntegrity);

// Switches the part in a hardpoint on or off.
void SetVehiclePartOn(object oVehicle, string sHardpoint, int bOn);

// Puts a new part into a hardpoint. "" takes the old one out.
void SetVehiclePart(object oVehicle, string sHardpoint, string sPart);

// Changes a number of oVehicle by nThousandths for fSeconds. sStat is one of mass, thrust,
// accel, brake, left_accel, right_accel, up_accel, down_accel, turn, pitch, yaw, roll,
// top_speed, boost_speed, shield, shield_recharge, sensors, signature, jump_time and spread.
// 500 makes it one and a half times as large, and -500 half as large. A new change of the same number with
// the same nKey takes the place of the old one, and 0 ends it.
void ChangeVehicleStat(object oVehicle, string sStat, int nThousandths, float fSeconds, int nKey = 0);

// Gives oVehicle an AI pilot. sPilot is its record, for example "kjk.vehicles:pilot/regular".
// "" takes the AI pilot away.
void SetVehiclePilot(object oVehicle, string sPilot, int nFaction = -1);

// Gives the AI pilot of oVehicle an order (PILOT_ORDER_...). PILOT_ORDER_FOLLOW and
// PILOT_ORDER_ATTACK need a vehicle as oTarget. With PILOT_ORDER_HOLD the vehicle stays where
// it is.
void SetPilotOrder(object oVehicle, int nOrder, object oTarget = OBJECT_INVALID);

// Sends the AI pilot of oVehicle to a place. nOrder is PILOT_ORDER_GO, PILOT_ORDER_HOLD or
// PILOT_ORDER_THEN. Call it once with PILOT_ORDER_GO or PILOT_ORDER_HOLD and then once with
// PILOT_ORDER_THEN for each other place, and the vehicle flies to all of them in this order.
void SetPilotOrderAtLocation(object oVehicle, int nOrder, location lWhere);

// Puts oCharacter into a seat of oVehicle at once, wherever oCharacter is. Without a name it
// is the first free seat.
void EnterVehicleSeat(object oVehicle, string sSeat = "", object oCharacter = OBJECT_SELF);

// Lets oCharacter out of its seat at once.
void LeaveVehicle(object oCharacter = OBJECT_SELF);

// An action. The character walks to oVehicle and sits down in a seat. Without a name it is the
// first free seat.
void ActionEnterSeat(object oVehicle, string sSeat = "", int bRun = 0);

// An action. The character gets out of its seat.
void ActionLeaveVehicle();

// The vehicle asks for a docking port in its reach, as the key of a pilot does.
void RequestDock(object oVehicle);

// The vehicle leaves its docking port.
void RequestUndock(object oVehicle);

// The record of the star system in which oWhat is. oWhat is a ship or a character. It is ""
// between the stars and in an area that belongs to no planet and no station.
string GetCurrentSystem(object oWhat = OBJECT_SELF);

// The record of the planet, the station or the point of interest near which oWhat is.
string GetCurrentPlace(object oWhat = OBJECT_SELF);

// What oShip does on its way to another place (JOURNEY_...).
int GetShipJourney(object oShip);

// The record of the place to which oShip is on its way. It is "" when it has no goal.
string GetShipJourneyGoal(object oShip);

// The next four functions start a journey as the pilot of the ship does, with the same rules.

// The ship jumps to another star system.
void JumpToSystem(object oShip, string sSystem);

// The ship flies fast to a planet, a station or a point of interest of the same star system.
// Without a name it flies where it points.
void CruiseToPlace(object oShip, string sPlace = "");

// The ship lands in an area. sSite is the record of a landing site.
void LandShip(object oShip, string sSite);

// The ship takes off from the area.
void LaunchShip(object oShip);

// The ship stops charging its drive, or it ends its fast flight. A jump that has begun goes on.
void StopShipJourney(object oShip);

// Says how good the crew member without a body in a seat of oVehicle is, from 0 to 255. Such a
// crew member works while nobody sits there. The skill counts like Dexterity modifier and
// Awareness for one who fires guns, and like Repair for one who repairs. A seat without such a
// crew member gets one. -1 stands for what the record of the seat says.
void SetCrewSkill(object oVehicle, string sSeat, int nSkill);

// How good the crew member without a body in a seat is. It is -1 when the seat has none.
int GetCrewSkill(object oVehicle, string sSeat);

// The player of the character oPlayer sees a screen of a mod. sScreen has the id of the mod in
// front of the name of the screen, for example "my-mod:market". The mod gets oAbout with
// everything that the player does there. In the script of a placeable it is the placeable.
void OpenModScreen(object oPlayer, string sScreen, object oAbout = OBJECT_SELF);

// The screen of a mod closes that the player of oPlayer has open.
void CloseModScreen(object oPlayer);

// The cargo of oVehicle has the mass nKilograms from now on, from 0 to 16000000. A vehicle that
// carries more speeds up more slowly and needs longer to stop.
void SetVehicleCargo(object oVehicle, int nKilograms);

// The mass of the cargo of oVehicle in kilograms. It is 0 for something that is no vehicle.
int GetVehicleCargo(object oVehicle = OBJECT_SELF);

// Locks a seat of oVehicle, or unlocks it when bLocked is FALSE. Nobody can enter a locked seat.
// Whoever sits there stays.
void SetVehicleSeatLocked(object oVehicle, string sSeat, int bLocked);

// Whether a seat of oVehicle is locked.
int GetIsVehicleSeatLocked(object oVehicle, string sSeat);

// Says who fires the guns of a seat of oVehicle while no player does. sGunner is a record of the
// kind gunner, for example "kjk.vehicles:gunner/veteran". With "" it is what the record of the
// seat says. A seat without a crew member gets one.
void SetVehicleGunner(object oVehicle, string sSeat, string sGunner);
