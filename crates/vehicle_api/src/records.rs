//! The records of vehicles, in the form that a mod writes them.

use std::collections::BTreeMap;

use record_types::{FieldError, FromRecord, Shape, ShownText, Value, choice, join, record};
use sim_core::Medium;

/// The kind in the id of a vehicle's record (`kjk.vehicles:vehicle/speeder_bike`).
pub const VEHICLE: &str = "vehicle";
/// The kind in the id of a handling record.
pub const HANDLING: &str = "handling";
/// The kind in the id of the record of an AI pilot.
pub const PILOT: &str = "pilot";
/// The kind in the id of a part's record.
pub const PART: &str = "part";
/// The kind in the id of the record of what a gun fires.
pub const SHOT: &str = "shot";
/// The kind in the id of a damage type's record.
pub const DAMAGE_TYPE: &str = "damage_type";
/// The kind in the id of the record of how a missile follows its target.
pub const GUIDANCE: &str = "guidance";
/// The kind in the id of the record of a path that vehicles follow.
pub const PATH: &str = "path";
pub const LOADOUT: &str = "loadout";
/// The kind in the id of the record of a creature that can be ridden.
pub const MOUNT: &str = "mount";
/// The kind in the id of the record of an AI gunner.
pub const GUNNER: &str = "gunner";
/// The kind in the id of the record of a formation.
pub const FORMATION: &str = "formation";
/// The kind in the id of the record of a fight between ships.
pub const ENCOUNTER: &str = "encounter";
/// The kind in the id of the record of a thing in space that nobody flies.
pub const OBJECT: &str = "object";

/// The kind in the id of the record of how well a ship hits another one.
pub const DUEL: &str = "duel";
/// The kind in the id of the record of something that stands in the rooms of ships.
pub const FURNITURE: &str = "furniture";

/// The channel of a seat that turns its turrets.
pub(crate) const TURRET: &str = "turret";

/// The kinds of records that this crate reads, each with its schema.
pub fn schemas() -> [(&'static str, Shape); 16] {
    [
        (VEHICLE, VehicleRecord::shape()),
        (HANDLING, ModelRecord::shape()),
        (PART, PartRecord::shape()),
        (LOADOUT, LoadoutRecord::shape()),
        (PILOT, ModelRecord::shape()),
        (SHOT, ShotRecord::shape()),
        (DAMAGE_TYPE, DamageTypeRecord::shape()),
        (GUIDANCE, GuidanceRecord::shape()),
        (PATH, PathRecord::shape()),
        (MOUNT, MountRecord::shape()),
        (GUNNER, GunnerRecord::shape()),
        (FORMATION, FormationRecord::shape()),
        (ENCOUNTER, EncounterRecord::shape()),
        (DUEL, DuelRecord::shape()),
        (OBJECT, ObjectRecord::shape()),
        (FURNITURE, FurnitureRecord::shape()),
    ]
}

record! {
    /// A vehicle, a ship, a gun emplacement or a station.
    pub struct VehicleRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The model that is drawn.
        model: Option<String> = None,
        /// Where the origin of the model is, in metres from the middle of the
        /// vehicle.
        model_at: [f32; 3] = [0.0; 3],
        /// How the model is turned: yaw, pitch and roll in degrees. With a yaw
        /// of 0 the vehicle's front is where the model's Y axis points, as on
        /// the games' creatures.
        model_turn_deg: [f32; 3] = [0.0; 3],
        /// The mass without any parts.
        mass_kg: f32,
        /// The mass that the vehicle can have with its parts. Without this number
        /// there is no limit.
        max_mass_kg: Option<f32> = None,
        /// The boxes that make up the hull, for shots and for collisions.
        hull: Vec<HullBox> = Vec::new(),
        /// The shapes that are drawn when the game has none of the models in `model`. Without
        /// them the boxes in `hull` are drawn. Shots and other vehicles never meet these shapes,
        /// so they should be about as large as the hull.
        outside: Vec<OuterShape> = Vec::new(),
        /// The exact shape of a large ship or a station, from files that `kjk bake
        /// collision` made. `my_mod:collision/station` is the file
        /// `collision/station.kjkcol` of the mod `my_mod`. Shots and other vehicles
        /// then meet this shape, and not the boxes in `hull`.
        collision: Vec<String> = Vec::new(),
        /// The room inside of a ship in which its crew walks about while the ship flies.
        inside: Option<InsideRecord> = None,
        /// The handling record for each medium that the vehicle can move in.
        tuning: TuningRecord = TuningRecord { air: None, vacuum: None, water: None },
        /// The wheels, each under its own name. A vehicle with the handling
        /// model `wheeled` needs them.
        wheels: BTreeMap<String, WheelRecord> = BTreeMap::new(),
        /// The path that the vehicle follows. A vehicle with the handling model
        /// `rail` needs one.
        path: Option<String> = None,
        /// How much damage the hull takes. A vehicle with 0 cannot be damaged.
        hull_points: i32 = 0,
        /// Damage never leaves the hull with fewer points than this, so a vehicle with such a
        /// number is never destroyed. It is for places that the story of a game needs. Its
        /// parts can still break.
        least_hull_points: i32 = 0,
        /// How strong the hull is. Each kind of damage says how much it does to
        /// each class.
        armour: ArmourClass = ArmourClass::Medium,
        /// How the shields of the vehicle are divided. Their strength comes from
        /// its shield generators, which are parts.
        shield_sides: ShieldSides = ShieldSides::FrontRear,
        /// What puts the vehicle out of action.
        disabled_by: DisabledBy = DisabledBy::Hull,
        /// How far the sensors of the vehicle reach. A vehicle with 0 has none. Its
        /// AI pilot then sees the others as far as the pilot's own record says, and
        /// it cannot lock a missile on anything.
        sensors_m: f32 = 0.0,
        /// How easy it is for the sensors of others to find the vehicle. With 0.5
        /// they have to be twice as close, and with 0 they never find it.
        signature: f32 = 1.0,
        /// Whether crafts that are docked here get all of their hull points and parts
        /// back after a while, as at a station with a workshop.
        repairs_docked: bool = false,
        /// How far the workshop of the vehicle reaches on the ground, in metres. It repairs the
        /// vehicles and the ships that stand there, and players can change their parts. The hull
        /// of a vehicle has to be so close to the middle of the workshop. Without this number the
        /// vehicle has no such workshop.
        workshop_m: Option<f32> = None,
        /// The seats, each under its own name.
        seats: BTreeMap<String, SeatRecord> = BTreeMap::new(),
        /// The places for parts, each under its own name.
        hardpoints: BTreeMap<String, HardpointRecord> = BTreeMap::new(),
        /// The part that a new vehicle has in each hardpoint.
        loadout: BTreeMap<String, String> = BTreeMap::new(),
        /// What happens to the vehicle when its pilot loses the connection.
        on_disconnect: DisconnectPolicy = DisconnectPolicy::Wait,
        /// A component of a mod, such as `my_mod:away`, with which the mod chooses this for each
        /// vehicle. The first byte of the vehicle's row says what happens. With 0 or without a row
        /// it is `on_disconnect`. 1 is `wait`, 2 is `ai` and 3 is `despawn`. The vehicle needs
        /// `autopilot` for `ai`.
        disconnect_by: Option<String> = None,
        /// The AI pilot who takes over with the policy `ai`: a record of the kind
        /// `pilot`.
        autopilot: Option<String> = None,
        /// Who carries out the orders that a player gives to the ship, such as to keep
        /// its left side to an enemy: a record of the kind `pilot`. Without this field
        /// it is `kjk.vehicles:pilot/helmsman`.
        helmsman: Option<String> = None,
        /// How long the vehicle stays after that with the policy `despawn`.
        despawn_after_s: u32 = 0,
        /// How long the vehicle stays in space after it was put out of action. Then it
        /// breaks up. Characters in its seats leave in its escape pods before that, and
        /// those without a pod drift in space (`adrift`). Without this number it never breaks
        /// up. A ship with an inside does not break up either.
        breaks_up_ms: Option<u32> = None,
        /// What somebody becomes who leaves the vehicle in space without an escape pod: a record
        /// of the kind `object` with a seat. Without this field it is
        /// `kjk.vehicles:object/person_adrift`.
        adrift: Option<String> = None,
        /// The sound of the engine, which plays without an end while the vehicle works. It is
        /// the name of a sound file of the game, or `ion`, `repulsor` or `motor` for an engine
        /// of kjk. Without this field the handling model says which engine of kjk it is.
        engine_sound: Option<String> = None,
        /// The sound of a vehicle out of action that breaks up.
        breaks_up_sound: Option<String> = None,
        /// Whether the vehicle also breaks up when it still works and nobody is in it, as
        /// an escape pod does that nobody needs any more. It needs `breaks_up_ms`.
        breaks_up_empty: bool = false,
        /// Whether AI pilots and AI gunners leave the vehicle alone.
        spared: bool = false,
        /// The scripts of the games (NWScript) that run when something happens to the
        /// vehicle, each under the name of the event: `entered`, `left`, `damaged`,
        /// `disabled`, `destroyed`, `docked` and `undocked`. The vehicle is their
        /// `OBJECT_SELF`.
        scripts: BTreeMap<String, String> = BTreeMap::new(),
    }
}

record! {
    /// A thing in space that nobody flies, such as a cargo capsule, a wreck, a mine or a buoy.
    /// It drifts on as it was created. Ships find it with their sensors, and shots hit it. What
    /// happens when a ship uses it is up to a mod, which hears the event
    /// `space.object.interacted`.
    pub struct ObjectRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The model that is drawn. Without a model the boxes of the hull are drawn.
        model: Option<String> = None,
        /// Where the origin of the model is, in metres from the middle of the object.
        model_at: [f32; 3] = [0.0; 3],
        /// How the model is turned: yaw, pitch and roll in degrees.
        model_turn_deg: [f32; 3] = [0.0; 3],
        /// The boxes that shots and ships hit.
        hull: Vec<HullBox> = Vec::new(),
        /// The shapes that are drawn when the game does not have the model, as for a vehicle.
        outside: Vec<OuterShape> = Vec::new(),
        /// The exact shape of a large object, such as an asteroid, from files that `kjk bake
        /// collision` made. Shots and ships then meet this shape, and not the boxes in `hull`.
        collision: Vec<String> = Vec::new(),
        /// Whether ships run into the object. They fly through one that is not solid, but shots
        /// hit it all the same.
        solid: bool = true,
        /// How much damage the object takes. At 0 points it is destroyed. An object that starts
        /// with 0 cannot be damaged.
        hull_points: i32 = 0,
        /// How strong the hull is. Each kind of damage says how much it does to each class.
        armour: ArmourClass = ArmourClass::Light,
        /// The sound of the object when it is destroyed.
        destroyed_sound: Option<String> = None,
        /// How easy it is for the sensors of ships to find the object. With 0.5 they have to be
        /// twice as close, and with 0 they never find it.
        signature: f32 = 1.0,
        /// Whether sensors cannot look through the object, as with a large asteroid.
        blocks_sensors: bool = false,
        /// Who uses the object.
        used_by: UsedBy = UsedBy::Key,
        /// How close the hull of a ship has to be to the middle of the object to use it, in
        /// metres. Nobody can use an object with 0.
        use_m: f32 = 0.0,
        /// What the player of a ship reads who can use the object with the key, such as "Take
        /// the capsule on board".
        use_text: Option<ShownText> = None,
        /// Whether the object is gone after a ship used it once.
        used_up: bool = false,
        /// How long the object stays, in seconds. Without this number it stays for good.
        stays_s: Option<u32> = None,
        /// The seats of the object, each under its own name. Somebody who drifts in space sits in
        /// one of them. A ship that uses the object takes them into its free seats. Without a
        /// model only the people in the seats are drawn.
        seats: BTreeMap<String, SeatRecord> = BTreeMap::new(),
        /// Whether a ship can take the object in tow with a tow line.
        towable: bool = true,
        /// How heavy the object is for a ship that tows it, in kilograms.
        mass_kg: f32 = 1000.0,
        /// The dock ports of the object, each under its own name. A tractor beam needs one to
        /// hold the object. They are hardpoints of the kind `dock`.
        ports: BTreeMap<String, HardpointRecord> = BTreeMap::new(),
        /// The scripts of the games (NWScript) that run when something happens to the
        /// object, each under the name of the event: `used`, `damaged`, `destroyed`, `docked`
        /// and `undocked`. The object is their `OBJECT_SELF`.
        scripts: BTreeMap<String, String> = BTreeMap::new(),
    }
}

choice! {
    /// Who uses an object in space.
    pub enum UsedBy {
        /// The pilot of a ship who presses the key for it.
        Key = "key",
        /// Every ship that comes close enough, as with a mine. A ship uses it again only after
        /// it was farther away.
        Near = "near",
    }
}

record! {
    /// The inside of a ship. It is a room that `walls` describes, or an area of the game that
    /// `area` names. The places of the room are in metres from the middle of the ship. X is
    /// forward, Y is left and Z is up, as for the hull.
    pub struct InsideRecord {
        /// The rooms by their names. Each has a floor, a ceiling and four walls.
        rooms: BTreeMap<String, RoomRecord> = BTreeMap::new(),
        /// The openings from one room to the next. Each is a box that is cut out of the walls,
        /// the floors and the ceilings of the rooms.
        doorways: Vec<BoxRecord> = Vec::new(),
        /// The stairs.
        stairs: Vec<StairsRecord> = Vec::new(),
        /// More boxes. They can be walls inside of a room, or a whole room without `rooms`.
        walls: Vec<RoomBox> = Vec::new(),
        /// The windows. Nobody gets through them, and space is seen through them. Each makes a
        /// hole of its size in the wall of a room.
        windows: Vec<RoomBox> = Vec::new(),
        /// What stands in the rooms.
        furniture: Vec<PlacedRecord> = Vec::new(),
        /// The area of the game that is the inside of the ship. A ship with an area has no
        /// rooms, walls, windows or furniture of its own.
        area: Option<InsideArea> = None,
        /// How strong the gravity inside is. 1 is that of the KOTOR games.
        gravity: f32 = 1.0,
        /// Only for a room. It is a wheel that turns about the X axis of the ship, and people
        /// stand with their feet away from this axis. `gravity` is the strength at this
        /// distance from the axis, in metres. Nearer to the axis it is weaker.
        wheel_m: Option<f32> = None,
        /// Whether the people inside feel how the ship speeds up, slows down and turns. It
        /// pushes them about when it is stronger than their hold on the floor.
        feels_flight: bool = false,
    }
}

record! {
    /// One room of a ship. The walls are outside of the box from `from` to `to`.
    pub struct RoomRecord {
        /// The rear right corner of the room on its floor.
        from: [f32; 3],
        /// The front left corner of the room under its ceiling.
        to: [f32; 3],
        /// How thick the walls, the floor and the ceiling are. Two rooms beside each other
        /// that are twice as far apart have no gap between their walls.
        wall_m: f32 = 0.15,
        /// The colour of the walls: how much red, green and blue light they reflect, each from
        /// 0 to 1. Without this field they are light grey.
        walls: Option<[f32; 3]> = None,
        /// The colour of the floor. Without this field it is that of the walls.
        floor: Option<[f32; 3]> = None,
        /// The colour of the ceiling. Without this field it is that of the walls.
        ceiling: Option<[f32; 3]> = None,
    }
}

record! {
    /// A box without a colour. Its sides are parallel to those of the ship, or to those of the
    /// piece of furniture that it belongs to.
    pub struct BoxRecord {
        /// The rear right corner at the bottom of the box.
        from: [f32; 3],
        /// The front left corner at the top of the box.
        to: [f32; 3],
    }
}

record! {
    /// Stairs from one floor to a higher one. They fill the box from `from` to `to`, and the
    /// last step is as high as the box.
    pub struct StairsRecord {
        /// The rear right corner at the bottom of the box.
        from: [f32; 3],
        /// The front left corner at the top of the box.
        to: [f32; 3],
        /// The direction in which the stairs go up, in degrees: 0 to the front of the ship, 90
        /// to its left side, 180 to its rear and 270 to its right side.
        up_deg: f32,
        /// The colour of the steps. Without this field they are grey.
        color: Option<[f32; 3]> = None,
    }
}

record! {
    /// A piece of furniture at its place in a ship.
    pub struct PlacedRecord {
        /// The record of the piece, such as `kjk.vehicles:furniture/chair`.
        kind: String,
        /// Where the middle of its foot is, in metres from the middle of the ship. For a piece
        /// that hangs on a wall it is a place on the wall.
        at: [f32; 3],
        /// The direction in which the piece looks, in degrees: 0, 90, 180 or 270. It looks to
        /// the front of the ship at 0 and to its left side at 90.
        facing_deg: f32 = 0.0,
        /// How long, wide and high the piece is. Without this field it has the size of its
        /// record.
        size: Option<[f32; 3]> = None,
        /// The main colour of the piece. Without this field it has that of its record.
        color: Option<[f32; 3]> = None,
    }
}

record! {
    /// One shape of the outside of a vehicle that has no model. X is the front of the vehicle, Y is
    /// its left side and Z is up.
    pub struct OuterShape {
        /// The middle of the shape, in metres from the middle of the vehicle.
        at: [f32; 3],
        /// Half of the length, the width and the height of the shape, in metres.
        half: [f32; 3],
        /// The form of the shape.
        kind: ShapeKind = ShapeKind::Box,
        /// The direction from one end of a cylinder or a ring to the other end.
        along: ShapeAxis = ShapeAxis::X,
        /// How wide and how high the front of the shape is, as a share of its rear. With
        /// `[1.0, 0.0]` a box is a wedge whose front is an edge, and with `[0.5, 0.5]` a cylinder
        /// gets thinner towards its front.
        front: [f32; 2] = [1.0, 1.0],
        /// How the shape is turned: yaw, pitch and roll in degrees.
        turn_deg: [f32; 3] = [0.0; 3],
        /// The colour of the shape: red, green and blue, each from 0 to 1.
        color: [f32; 3] = [0.45, 0.48, 0.53],
        /// Whether the shape glows in its colour, such as a row of windows or an engine.
        glows: bool = false,
        /// Whether the vehicle has the same shape on its other side too, as in a mirror.
        both_sides: bool = false,
    }
}

record! {
    /// Something that can stand in the rooms of ships. X is where it looks, Y is its left side
    /// and Z is up. The middle of its foot is at `[0, 0, 0]`. A piece for a wall has the wall
    /// behind it at x = 0.
    pub struct FurnitureRecord {
        /// How long, wide and high the piece is, in metres. A ship can give it another size.
        size: [f32; 3],
        /// The main colour: how much red, green and blue light it reflects, each from 0 to 1.
        color: [f32; 3],
        /// How bright the shapes that glow light the room. A lamp under a ceiling has 1.
        light: f32 = 0.0,
        /// The boxes that nobody gets through. Without this field the piece stops nobody.
        solids: Vec<BoxRecord> = Vec::new(),
        /// What is drawn.
        shapes: Vec<ShapeRecord>,
    }
}

choice! {
    /// The form of one part of a piece of furniture.
    pub enum ShapeKind {
        /// A box.
        Box = "box",
        /// A cylinder that fills the box.
        Cylinder = "cylinder",
        /// The outer edge of a cylinder, without the rest of it.
        Ring = "ring",
    }
}

choice! {
    /// A direction of a piece of furniture.
    pub enum ShapeAxis {
        X = "x",
        Y = "y",
        Z = "z",
    }
}

record! {
    /// One part of a piece of furniture, as it is drawn.
    pub struct ShapeRecord {
        /// The rear right corner at the bottom of the box around the shape.
        from: [f32; 3],
        /// The front left corner at the top of the box around the shape.
        to: [f32; 3],
        /// The form of the shape.
        kind: ShapeKind = ShapeKind::Box,
        /// The direction from one end of a cylinder or a ring to the other end.
        along: ShapeAxis = ShapeAxis::Z,
        /// How far the front of the shape leans down, in degrees. It turns around its middle.
        pitch_deg: f32 = 0.0,
        /// The colour of the shape. Without this field it has the main colour of the piece.
        color: Option<[f32; 3]> = None,
        /// Whether the shape glows in its colour.
        glows: bool = false,
    }
}

record! {
    /// An area of the game that is the inside of a ship. The seats, their exits and the repair
    /// spots of the ship are measured from the middle of the ship as always, and `at` and
    /// `facing_deg` say where in the area that is. A game has each area once, so only one ship
    /// at a time has it as its inside.
    pub struct InsideArea {
        /// The module of the area, such as `ebo_m12aa`.
        module: String,
        /// The modules of the other areas of the same ship. The doors of the game lead there,
        /// and these areas fly with the ship too.
        more: Vec<String> = Vec::new(),
        /// Where the middle of the ship is in the area `module`, in metres. The areas of the
        /// games are often larger than the hull, so it is best to let one place fit, such as
        /// the cockpit.
        at: [f32; 3] = [0.0; 3],
        /// Where the front of the ship points in the area, in degrees. 0 is along the X axis
        /// of the area, and 90 is along its Y axis.
        facing_deg: f32 = 0.0,
        /// Where people come in, for the ship's hardpoints of the kinds `dock`, `breach` and
        /// `ramp`, each under the name of the hardpoint. One without an entry leads to the
        /// place where the area `module` begins.
        doors: BTreeMap<String, AreaDoor> = BTreeMap::new(),
    }
}

record! {
    /// Where people come into an area that is the inside of a ship. It is the place of a door or
    /// a waypoint (`tag`), or a place of its own (`at`). The way back to the port or the ramp
    /// begins behind that place.
    pub struct AreaDoor {
        /// The area, when it is one of the others of the ship. A ramp cannot lead there.
        module: Option<String> = None,
        /// The tag of a door or a waypoint. People come in there as they do in the game.
        tag: Option<String> = None,
        /// The place on the floor, in metres of the area.
        at: Option<[f32; 3]> = None,
        /// The direction in which people come in at `at`, in degrees like `facing_deg` of the
        /// area.
        facing_deg: f32 = 0.0,
    }
}

record! {
    /// One box inside of a ship. Its sides are parallel to those of the ship.
    pub struct RoomBox {
        /// The rear right corner at the bottom of the box.
        from: [f32; 3],
        /// The front left corner at the top of the box.
        to: [f32; 3],
        /// How much red, green and blue light the box reflects, each from 0 to 1. Without
        /// this field it is grey.
        color: Option<[f32; 3]> = None,
    }
}

record! {
    /// One box of a hull. X is forward, Y is left and Z is up.
    pub struct HullBox {
        /// The middle of the box, in metres from the middle of the vehicle.
        at: [f32; 3],
        /// Half the length, the width and the height of the box, in metres.
        half: [f32; 3],
        /// How the box is turned: yaw, pitch and roll in degrees.
        turn_deg: [f32; 3] = [0.0; 3],
    }
}

record! {
    /// One wheel of a vehicle, or one of the wheels that a track runs over.
    pub struct WheelRecord {
        /// Where the middle of the wheel is while the vehicle stands on level
        /// ground, in metres from the middle of the vehicle.
        at: [f32; 3],
        /// Half the height of the wheel.
        radius_m: f32,
        /// How wide the wheel is. Only the view uses it.
        width_m: f32 = 0.3,
        /// Whether the wheel turns to the side with the steering. Only the view
        /// uses it.
        steers: bool = false,
        /// Whether the engine drives the wheel. A vehicle speeds up and brakes
        /// with the wheels that it drives and that touch the ground.
        drives: bool = true,
        /// The node of the vehicle's model that is the wheel.
        node: Option<String> = None,
    }
}

record! {
    /// A path that vehicles follow, such as a race track or the rails of a train.
    pub struct PathRecord {
        /// The places that the path goes through, in metres of the area. The
        /// path is a smooth curve from one to the next.
        points: Vec<[f32; 3]>,
        /// Whether the path goes back from the last place to the first one.
        closed: bool = false,
    }
}

record! {
    /// A creature that characters can ride. It stays an ordinary creature with its
    /// own sheet and its own mind. While a player steers it, it goes where the
    /// player wants.
    pub struct MountRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The creatures that this record is for, by the names of their
        /// templates. That is the name of the `.utc` file without its ending.
        creatures: Vec<String>,
        /// How long, wide and high the creature is, in metres. A rider gets off
        /// next to it, and the camera keeps its distance from it.
        size_m: [f32; 3] = [2.5, 1.2, 2.0],
        /// How fast the creature turns.
        turn_deg_s: f32 = 90.0,
        /// How much faster it gets each second.
        accel_m_s2: f32 = 3.0,
        /// How much slower it gets each second when the rider lets go or brakes.
        brake_m_s2: f32 = 5.0,
        /// How fast it goes backwards.
        reverse_m_s: f32 = 1.0,
        /// How long it takes to get its whole stamina back.
        rest_s: f32 = 30.0,
        /// The ways to go, each under its own name, such as `walk` and `run`.
        gaits: BTreeMap<String, GaitRecord>,
        /// The seats, each under its own name. The places are in metres from
        /// the ground between the creature's feet.
        seats: BTreeMap<String, SeatRecord>,
        /// How heavy the creature is, in kilograms. Its parts and its cargo make it heavier,
        /// and then it needs longer to get faster and to stop.
        mass_kg: f32 = 500.0,
        /// The mass that the creature can have with its parts. Without this number there is
        /// no limit.
        max_mass_kg: Option<f32> = None,
        /// The places for a saddle, a barding, saddlebags and other parts, each under its own
        /// name. Shots hit the creature and never these parts. `half` is only the size of the
        /// box that is drawn for a part without a model.
        hardpoints: BTreeMap<String, HardpointRecord> = BTreeMap::new(),
        /// The part that a creature has in each hardpoint when the game sees it for the first
        /// time.
        loadout: BTreeMap<String, String> = BTreeMap::new(),
    }
}

record! {
    /// One way of a riding creature to go.
    pub struct GaitRecord {
        /// How fast it is.
        speed_m_s: f32,
        /// How long the creature can go like this until it is out of breath. A
        /// gait without this number never tires it.
        stamina_s: Option<f32> = None,
        /// How fast the creature turns in this gait, when that is another number
        /// than the creature's own.
        turn_deg_s: Option<f32> = None,
        /// Which animation the legs show. Without this the slowest gait walks and
        /// the others run.
        legs: Option<Legs> = None,
    }
}

choice! {
    /// The animation of a creature's legs.
    pub enum Legs {
        Walk = "walk",
        Run = "run",
    }
}

record! {
    /// The handling record that a vehicle uses in each medium.
    pub struct TuningRecord {
        /// In air, on the ground and over it.
        air: Option<String> = None,
        /// In space.
        vacuum: Option<String> = None,
        /// Under water.
        water: Option<String> = None,
    }
}

impl TuningRecord {
    /// Each medium with its name in the record and its handling record.
    pub fn of_media(&self) -> [(Medium, &'static str, Option<&str>); 3] {
        [
            (Medium::Air, "air", self.air.as_deref()),
            (Medium::Vacuum, "vacuum", self.vacuum.as_deref()),
            (Medium::Water, "water", self.water.as_deref()),
        ]
    }
}

choice! {
    /// How strong the hull of a vehicle is.
    pub enum ArmourClass {
        /// Bikes, speeders and creatures.
        Light = "light",
        /// Fighters, freighters and small ground vehicles.
        Medium = "medium",
        /// Tanks, large walkers and gunships.
        Heavy = "heavy",
        /// Large warships and stations.
        Capital = "capital",
    }
}

choice! {
    /// Which sides of a vehicle have a shield of their own.
    pub enum ShieldSides {
        /// The front half and the rear half.
        FrontRear = "front_rear",
        /// The front, the rear, the left and the right.
        Quadrants = "quadrants",
    }
}

choice! {
    /// Where the camera of a player in a seat is. A player whose camera is in first
    /// person looks out from the seat instead.
    pub enum SeatCamera {
        /// Behind the vehicle and over it.
        Chase = "chase",
        /// Behind the vehicle, closer to it and lower.
        ChaseLow = "chase_low",
        /// Behind the first turret of the seat, on the outside of the hull.
        Turret = "turret",
        /// At the eyes of the character, inside of the vehicle. The view leans with the
        /// vehicle. A vehicle with an inside shows its room around the camera, without its
        /// hull.
        Cockpit = "cockpit",
        /// Around the vehicle, further away than `chase`. The player looks around freely, and
        /// the mouse wheel brings the camera closer. The view does not steer the vehicle.
        Orbit = "orbit",
        /// On the path of the vehicle, behind it. The camera looks ahead along the path.
        /// Behind a vehicle without a path it keeps its place.
        Rail = "rail",
    }
}

impl SeatCamera {
    /// Whether where the player looks has nothing to do with where the vehicle goes. The keys
    /// and the joystick alone steer the vehicle then.
    pub const fn looks_around(self) -> bool {
        matches!(self, Self::Orbit | Self::Rail)
    }
}

choice! {
    /// What puts a vehicle out of action.
    pub enum DisabledBy {
        /// Its hull has no points left.
        Hull = "hull",
        /// Every part in a hardpoint with `required = true` is destroyed. The hull
        /// can be without points before that, and the vehicle still works.
        Parts = "parts",
    }
}

choice! {
    /// What becomes of a vehicle whose pilot lost the connection.
    pub enum DisconnectPolicy {
        /// It goes on under its flight assist until the pilot comes back.
        Wait = "wait",
        /// The ship's own pilot takes over.
        Ai = "ai",
        /// It is removed after a while.
        Despawn = "despawn",
    }
}

choice! {
    /// What a seat is for.
    pub enum SeatKind {
        Pilot = "pilot",
        Copilot = "copilot",
        Gunner = "gunner",
        Engineer = "engineer",
        /// Steers something from a distance, such as a small droid. The seat then has
        /// `remote_m`.
        Operator = "operator",
        Passenger = "passenger",
        /// Rides on a creature.
        Rider = "rider",
    }
}

record! {
    /// A seat of a vehicle or of a riding creature.
    pub struct SeatRecord {
        /// The place of the seat in lists. The seat with the smallest number is
        /// the first one.
        order: i32 = 0,
        /// The name of the seat that the player reads. Without it the player reads the name
        /// of the seat in the record.
        name: Option<ShownText> = None,
        /// What the seat is for.
        kind: SeatKind,
        /// Where the character sits, in metres from the middle of the vehicle. For a seat
        /// with `remote_m` it is where the player looks out in first person.
        at: [f32; 3],
        /// Only for an `operator`. How far away from the vehicle the character can be, in
        /// metres. The character does not get in, but stays where it stands. It can take
        /// the seat from anywhere within this distance, and it loses the seat when the
        /// vehicle is farther away.
        remote_m: Option<f32> = None,
        /// Which way the character looks, in degrees to the left of forward.
        facing_deg: f32 = 0.0,
        /// The animation of a character in the seat: the name of a row of
        /// `animations.2da`, or the id of an animation of a mod, such as `my_mod:anim/sit`. A
        /// character whose model lacks it sits as on a chair.
        pose: Option<String> = None,
        /// What the character's hands and feet hold on to.
        ik: GripRecord = GripRecord {
            hands: Vec::new(),
            hands_at: Vec::new(),
            feet: Vec::new(),
            feet_at: Vec::new(),
        },
        /// The animation of entering the seat, by the same names as in `pose`. The character
        /// goes from where it stands to the seat in the meantime, and the seat controls nothing
        /// until the character sits. It needs `enter_ms`.
        enter: Option<String> = None,
        /// How long the character needs to enter, in milliseconds.
        enter_ms: u16 = 0,
        /// The animation of leaving the seat. It needs `leave_ms`.
        leave: Option<String> = None,
        /// How long the character needs to leave, in milliseconds. A character that leaves a
        /// vehicle faster than the rule `vehicles.seats.jump_off_m_s` jumps off at once.
        leave_ms: u16 = 0,
        /// Where a character stands after leaving, in metres from the middle of
        /// the vehicle. The first place that is not blocked is used. When all of
        /// them are blocked, places around the hull are tried too. In a ship
        /// with an inside the places are inside.
        exits: Vec<[f32; 3]> = Vec::new(),
        /// What the seat controls. The channels of the engine are `flight`, `helm`,
        /// `turret`, `weapon`, `power`, `systems` and `repair`. A character in a
        /// seat with the channel `helm` or `flight` can order the ship to fly by
        /// itself. A character in a seat with the channel `repair` repairs the part of
        /// the vehicle that is damaged the most, without pressing a key. `weapon.0`
        /// stands for the
        /// guns whose hardpoints have the group 0. The first group in the list
        /// fires with the attack button, and the second one with the button of
        /// the other attack. A channel of a mod begins with the ID of the mod, such
        /// as `my_mod:sensors`. The keys of the mod with this channel work in the seat.
        channels: Vec<String> = Vec::new(),
        /// Who fires the guns of the seat while nobody sits in it: a record of the
        /// kind `gunner`. This crew member has no body, so a large ship does not need
        /// a character for each of its turrets. A companion in the seat fires as well
        /// as this gunner does.
        crew: Option<String> = None,
        /// How good the crew member without a body is. It is worth as much as so many
        /// points of Dexterity modifier and Awareness of a companion who fires, or as
        /// so many ranks in Repair of one who repairs. A seat with this field has such
        /// a crew member even without the field `crew`.
        crew_skill: Option<u8> = None,
        /// The camera of the player in the seat. Without this field a seat that turns
        /// turrets has the camera `turret`, and every other seat has `chase`.
        camera: Option<SeatCamera> = None,
        /// Where the camera `cockpit` is, in metres from the middle of the vehicle. Without
        /// this field it is where the eyes of a sitting character are. A player who uses first
        /// person looks out from the same place.
        camera_at: Option<[f32; 3]> = None,
        /// Whether shots can hit the character in the seat, who can also use a
        /// pistol there.
        open: bool = false,
        /// Only a member of this faction can enter. It is a record of the kind `faction`.
        faction: Option<String> = None,
        /// Only with `faction`. The lowest rank that can enter, by its name in the record of
        /// the faction. Without this field every member can.
        rank: Option<String> = None,
        /// Nobody can enter until a mod or a script unlocks the seat.
        locked: bool = false,
        /// A script of the game that decides whether a character can enter. It runs for the
        /// vehicle, and the character is its entering object. A number other than 0 lets the
        /// character in. When the area does not have the script, nobody gets in.
        check: Option<String> = None,
    }
}

record! {
    /// What a character in a seat holds on to. Every list has an entry for the left side and
    /// one for the right side of the character.
    pub struct GripRecord {
        /// The nodes of the vehicle's model that the hands hold. The hands go along when the
        /// nodes move.
        hands: Vec<String> = Vec::new(),
        /// Where the palms of the hands are, in metres along the axes of the vehicle. They count
        /// from the nodes in `hands`, or from the middle of the vehicle without them.
        hands_at: Vec<[f32; 3]> = Vec::new(),
        /// The nodes of the vehicle's model that the feet stand on.
        feet: Vec<String> = Vec::new(),
        /// Where the soles of the feet are under the ankles, in the same way.
        feet_at: Vec<[f32; 3]> = Vec::new(),
    }
}

record! {
    /// A place for a part.
    pub struct HardpointRecord {
        /// The place of the hardpoint in lists.
        order: i32 = 0,
        /// Which kinds of parts fit, such as `engine`, `booster` or `weapon`.
        kinds: Vec<String>,
        /// The name of the place that the player reads. Without it the player reads the
        /// name of the hardpoint in the record.
        name: Option<ShownText> = None,
        /// The largest part that fits, from 1 to 5.
        size: u8 = 1,
        /// Where the part is, in metres from the middle of the vehicle.
        at: [f32; 3] = [0.0; 3],
        /// Which way the part looks: yaw, pitch and roll in degrees.
        turn_deg: [f32; 3] = [0.0; 3],
        /// The node of the vehicle's model that the part's model is drawn at.
        socket: Option<String> = None,
        /// How far a turret here can turn.
        arc: Option<ArcRecord> = None,
        /// Half the size of the box where a shot hits the part, in metres. For
        /// a dock port and a ramp it is the size of the doorway.
        half: Option<[f32; 3]> = None,
        /// Only for a ramp. `at` is then the middle of the doorway at the foot of the
        /// ramp, where people step onto the ground. This field is the middle of the
        /// doorway inside of the ship that leads there, in metres from the middle of
        /// the vehicle. Without it the ramp is a part of the inside, and people walk
        /// down on it.
        door_at: Option<[f32; 3]> = None,
        /// Only for a dock port. Whether it also docks at a hardpoint of the kind
        /// `breach` on another vehicle, where its crew breaks through the hull.
        breaches: bool = false,
        /// Only for a dock port. Only a ship can dock here that has a member of this faction in
        /// one of its seats. It is a record of the kind `faction`. Every ship can dock at a
        /// vehicle that is out of action.
        faction: Option<String> = None,
        /// Only for a hardpoint of the kind `dock` or `breach`. A component of a mod, such as
        /// `my_mod:hatch`. The first byte of the vehicle's row says what the port does. With 0
        /// or without a row it is open. With 1 nobody walks through its doorway. With 2 it
        /// takes no ship either. The mod decides what each of them means, for example locked,
        /// sealed or hacked.
        shut_by: Option<String> = None,
        /// Only with `faction`. The lowest rank that can dock here, by its name in the record
        /// of the faction. Without this field every member can.
        rank: Option<String> = None,
        /// Where a character stands to repair the part, in metres from the middle of
        /// the vehicle. In a ship with an inside the place is inside. Without this
        /// field only a crew member in a seat with the channel `repair` and a station
        /// can repair the part.
        repair_at: Option<[f32; 3]> = None,
        /// Only for a hardpoint of the kind `pod`. Where a character inside of the ship
        /// stands to get into the escape pod, in metres from the middle of the vehicle.
        /// Without this field only somebody in a seat can use the pod.
        enter_at: Option<[f32; 3]> = None,
        /// Which guns fire together. A seat with the channel `weapon.1` fires
        /// the guns of group 1.
        group: u8 = 0,
        /// Whether the vehicle needs a part here. A vehicle with `disabled_by =
        /// "parts"` is out of action when all of these parts are destroyed.
        required: bool = false,
    }
}

record! {
    /// A set of parts for a vehicle. The console command `vehicle` makes a vehicle
    /// with these parts, and `refit` puts them into the vehicle of the player.
    pub struct LoadoutRecord {
        /// The name that the player reads.
        name: ShownText,
        /// The vehicle that the parts are for.
        vehicle: String,
        /// The part in each hardpoint. A hardpoint that is not in this list stays
        /// empty.
        parts: BTreeMap<String, String> = BTreeMap::new(),
    }
}

record! {
    /// How far a turret can turn, in degrees from the way that its hardpoint
    /// looks.
    pub struct ArcRecord {
        /// The furthest to the right and to the left.
        yaw_deg: [f32; 2],
        /// The furthest down and up.
        pitch_deg: [f32; 2],
        /// How far it turns in a second.
        turn_deg_s: f32 = 90.0,
    }
}

record! {
    /// Somebody who fires the turrets of a seat that no player is in.
    pub struct GunnerRecord {
        /// What picks the target. The policy `threat` comes with kjk. It takes the
        /// enemy with the most points of `near`, `attacker` and `weak`.
        policy: String = crate::OWN_POLICY.into(),
        /// How long the gunner aims with the same mistake. After that it makes
        /// another one.
        reaction_ms: u16 = 600,
        /// How far the gunner aims past the enemy at most.
        aim_error_deg: f32 = 1.0,
        /// The gunner fires when the guns point closer to the right direction than
        /// this.
        fire_angle_deg: f32 = 3.0,
        /// The gunner fires from this share of the reach of the guns on.
        range_share: f32 = 0.8,
        /// The points of an enemy that is right next to the vehicle. One at the end
        /// of the range has 0.
        near: f32 = 1.0,
        /// The points of an enemy that attacks this vehicle.
        attacker: f32 = 1.0,
        /// The points of an enemy with almost no hull left. One without damage has 0.
        weak: f32 = 0.5,
        /// The points of the enemy that the gunner fires at already.
        keep: f32 = 0.3,
    }
}

record! {
    /// How the ships of a squad fly and fight together.
    pub struct FormationRecord {
        /// The places of the ships behind the leader, in metres forward, to the left
        /// and up from the leader. The first ship has the first place. A squad that
        /// has more ships than places forms another row behind them.
        places: Vec<[f32; 3]>,
        /// How far this next row is behind the last ship.
        row_m: f32 = 40.0,
        /// How many ships attack the same enemy while there are others.
        attackers: u8 = 2,
        /// The squad attacks enemies that are at most this far from its leader. The
        /// ships come back into the formation when there are none.
        engage_m: f32 = 4_000.0,
    }
}

record! {
    /// How the shots of a ship hit another one. The points count before the shields and the
    /// armour.
    pub struct HitsRecord {
        /// How many points the shots take away in a second, on average over many attack
        /// runs and the pauses between them.
        points: f32,
        /// How many points a single hit takes away.
        hit: f32,
        /// How many points a single attack run takes away. A run has one of these five
        /// sizes, and each of them is as likely as the others.
        runs: [f32; 5],
        /// How many seconds a run of each size takes from its first hit to its last one.
        lasts: [f32; 5] = [0.0, 0.0, 1.0, 3.0, 6.0],
    }
}

record! {
    /// How well a ship hits another one, for the fights that no player sees. The program
    /// `matchups` measures it in full fights. A pilot without a record uses the one of another
    /// pilot in the same ship. When there is none, the numbers are estimated.
    /// Attacks of a kind that the record does not have never hit.
    pub struct DuelRecord {
        /// The vehicle that attacks.
        ship: String,
        /// The record of its pilot.
        pilot: String,
        /// The vehicle that it attacks.
        target: String,
        /// The record of the target's pilot. How well that one flies changes how often the ship
        /// hits. A record without it counts for all pilots that have no record of their own.
        against: Option<String> = None,
        /// When both groups pass each other at the start. Here `points` is for the whole pass
        /// and not for a second.
        pass: Option<HitsRecord> = None,
        /// How many seconds the ship needs from the start of the fight until its first attack
        /// run after the pass.
        turn_s: f32 = 30.0,
        /// How many seconds it takes until two ships meet after one of them has turned on the
        /// other one.
        meet_s: f32 = 6.0,
        /// How many seconds a ship keeps its target in sight on average. After that it looks
        /// for another one.
        keeps_s: f32 = 100.0,
        /// While the target attacks another ship that does not attack it, or nobody.
        open: Option<HitsRecord> = None,
        /// While the target and another ship attack each other.
        busy: Option<HitsRecord> = None,
        /// When the target has turned on this ship and both meet. Here `points` is for the
        /// whole meeting and not for a second.
        held: Option<HitsRecord> = None,
        /// The same when this ship has turned on a target that attacked it already.
        late: Option<HitsRecord> = None,
        /// While both have attacked each other for more than 15 seconds.
        duel: Option<HitsRecord> = None,
        /// While the target flees.
        chase: Option<HitsRecord> = None,
        /// What the turrets take away from another enemy than the target, while there is
        /// one.
        beside: Option<HitsRecord> = None,
    }
}

choice! {
    /// Whom the ships of a group help.
    pub enum EncounterSide {
        /// They attack the ship of the players.
        Enemy = "enemy",
        /// They fly with the ship of the players and hear its orders. At a point of
        /// interest they only have the same enemies.
        Ally = "ally",
    }
}

record! {
    /// A fight between ships. It takes the place of a turret fight of the game, it waits
    /// for ships on a lane between two star systems, or it goes on at a point of interest
    /// when a player comes there.
    pub struct EncounterRecord {
        /// The modules whose turret fight this fight takes the place of, such as
        /// `m12ab`. The story goes on afterwards as the scripts of the module say. A
        /// fight in open space has none.
        replaces: Vec<String> = Vec::new(),
        /// The ship of the players. A fight in open space has none, because it is the
        /// ship that comes along there.
        ship: Option<EncounterShip> = None,
        /// The other ships. Each group has a name of its own.
        groups: BTreeMap<String, EncounterGroup>,
    }
}

record! {
    /// The ship that the players are in.
    pub struct EncounterShip {
        /// A record of the kind `vehicle` or `loadout`.
        ship: String,
        /// Where the ship is when the fight begins, in metres in the area of the
        /// module.
        at_m: [f32; 3] = [0.0; 3],
        /// Where the ship looks then, in degrees to the left of the X axis of the
        /// area.
        facing_deg: f32 = 0.0,
        /// The seat of the first player. Without this name it is the seat that steers
        /// the ship. The other characters of the party get the other seats, and those
        /// with turrets come first.
        seat: Option<String> = None,
    }
}

record! {
    /// Ships that come to the fight together.
    pub struct EncounterGroup {
        /// A record of the kind `vehicle` or `loadout`.
        ship: String,
        /// The AI pilot of each ship: a record of the kind `pilot`.
        pilot: String,
        /// How many ships there are.
        count: u8 = 1,
        /// Whom the ships help.
        side: EncounterSide = EncounterSide::Enemy,
        /// How the ships fly together: a record of the kind `formation`.
        formation: String = "kjk.vehicles:formation/arrowhead".into(),
        /// Where the first ship is when the group comes, in metres forward, to the left
        /// and up from the ship of the players. Allies come at their places in the
        /// formation behind that ship instead. At a point of interest the place is
        /// measured from there, along the axes of the star system.
        at_m: [f32; 3] = [2_000.0, 0.0, 0.0],
        /// Where the ships look then, in degrees to the left of where the ship of the
        /// players looks. With 180 they fly towards it. At a point of interest it is to
        /// the left of the X axis of the star system.
        facing_deg: f32 = 180.0,
        /// How many seconds after the beginning of the fight the group comes. At a point
        /// of interest the fight begins when the first player comes there.
        after_s: f32 = 0.0,
        /// How much of its hull the first ship and the last ship of the group have left,
        /// from 0 to 1. The ships between them have something in between.
        hull: [f32; 2] = [1.0, 1.0],
        /// How many of the ships are out of action already when the group comes. They are
        /// the last ones of the group, and they float in space.
        adrift: u8 = 0,
        /// The faction of the ships: the number of a row in `repute.2da`. Without it
        /// enemies have the hostile faction 1. Ships whose faction is neutral to the
        /// players leave them alone. Only a fight in open space can have it.
        faction: Option<u8> = None,
        /// The name of the group that these ships attack from the beginning. It has to
        /// come at the same time, and the two factions have to be enemies.
        attacks: Option<String> = None,
        /// The name of the group at whose ships these ships are docked in the beginning. It
        /// has to come at the same time and be on the same side. Each ship gets the first
        /// free dock port that it fits. A ship without a port comes at its place in the
        /// formation. The carrier lets the ships go one after the other when an enemy is
        /// within the range of its sensors.
        docked_at: Option<String> = None,
    }
}

record! {
    /// A part that a vehicle can have in a hardpoint.
    pub struct PartRecord {
        /// The name that the player reads.
        name: ShownText,
        /// What the part is, such as `engine`. It fits a hardpoint that names
        /// the same kind.
        kind: String,
        /// How large the part is, from 1 to 5.
        size: u8 = 1,
        /// How much heavier the part makes the vehicle.
        mass_kg: f32 = 0.0,
        /// How many credits a workshop asks for the part.
        price: u32 = 0,
        /// How much damage the part takes until it breaks.
        points: u16 = 100,
        /// How much power the part uses. This matters only in a vehicle with a part
        /// that makes power. A part that gets too little power does not work.
        power_draw: i32 = 0,
        /// How much power the part makes. The engines, the shields, the weapons and
        /// the other parts of the vehicle share it.
        power_output: i32 = 0,
        /// Which parts stop first when there is too little power for all parts that share
        /// it. The part with the smallest number stops first. Of two parts with the same
        /// number the one whose hardpoint comes later in the list stops first.
        priority: i32 = 0,
        /// How much hotter the part gets in a second of work, in percent of what it
        /// can take. At 100 percent it stops until it has cooled down. A gun works
        /// from a shot until it can fire again, a part with `active` while its effect
        /// lasts, an engine while the pilot boosts, and any other part always.
        heat_per_s: f32 = 0.0,
        /// How much the part changes the numbers of the vehicle while it works. A
        /// name ends with `_mul` for a factor and has `_add_` before the unit for a
        /// sum.
        tuning_deltas: BTreeMap<String, f32> = BTreeMap::new(),
        /// The numbers of the vehicle that each part of this kind changes by chance, as a
        /// crafted part does. Each has the smallest and the largest change in thousandths, such
        /// as `[-20, 80]`. A part gets up to four of them, and it keeps them for good.
        rolled: BTreeMap<String, [i32; 2]> = BTreeMap::new(),
        /// What the part does when its key is pressed.
        active: Option<ActiveRecord> = None,
        /// The function of a mod that works for the part, as the mod's id and the name of the
        /// function: `my_mod:cloak`. The mod declares it in `[vehicle.parts.cloak]`. It has a
        /// turn some times in a second while the part is in a vehicle, and also when the effect
        /// of `active` begins or ends.
        hook: Option<String> = None,
        /// How the part fires, when it is a gun.
        gun: Option<GunRecord> = None,
        /// What shield the part makes, when it is a shield generator.
        shield: Option<ShieldRecord> = None,
        /// Makes the part a jump drive. A jump to another star system takes this many
        /// times as long as usual. A ship without a drive that works cannot jump, and
        /// the fastest drive counts when it has several.
        jump_drive: Option<f32> = None,
        /// Makes the part an escape pod, which has the kind `pod`. This is the vehicle
        /// that somebody leaves the ship in: a record of the kind `vehicle`. After that
        /// the part has no points left, and only a station with a workshop can replace it.
        pod: Option<String> = None,
        /// The places for other parts on this part, each under its own name. The turret of
        /// a ship can have places for two guns. A part in one of them is named by both
        /// places in a list of parts, such as `turret_top/left`.
        hardpoints: BTreeMap<String, OwnPlaceRecord> = BTreeMap::new(),
        /// The part in each of these places when the part is new. A place that is not in
        /// this list is empty.
        loadout: BTreeMap<String, String> = BTreeMap::new(),
        /// The model that is drawn at the hardpoint.
        model: Option<String> = None,
        /// The model that is drawn when the first one is not installed.
        fallback_model: Option<String> = None,
        /// Where the origin of the model is, in metres from the hardpoint and along
        /// the axes of the hardpoint.
        model_at: [f32; 3] = [0.0; 3],
        /// How the model is turned: yaw, pitch and roll in degrees. With a yaw of 0
        /// the model's Y axis points where the hardpoint looks.
        model_turn_deg: [f32; 3] = [0.0; 3],
        /// How many times as large as usual the model is drawn.
        model_scale: f32 = 1.0,
        /// Simpler models of the part for a camera that is farther away.
        lods: Vec<LodRecord> = Vec::new(),
        /// The red, green and blue that the vehicle is painted in, from 0 to 1. The colours of
        /// its model are multiplied by them. When several parts have a paint, the first one
        /// counts.
        paint: Option<[f32; 3]> = None,
        /// The red, green and blue of the light that the part makes, from 0 to 1. The effect
        /// `trail` of the field `vfx` has this colour.
        glow: Option<[f32; 3]> = None,
        /// The effects of the part, by the moment they show at. `engine_trail` shows while the
        /// pilot gives thrust, `boost_trail` while the vehicle boosts, and `active` while the
        /// effect of the part's key lasts. Each is the name of an effect model of the game or
        /// of a mod. `trail` is a streak of light of kjk behind the part.
        vfx: BTreeMap<String, String> = BTreeMap::new(),
        /// The sounds of the part, by the moment they play at. `engine` plays without an end
        /// while an engine works, `active` when the effect of the part begins, and `breaks` when
        /// the part breaks. Each is the name of a sound file of the game. `engine_loop` is another
        /// name for `engine`. `engine` can also be `ion`, `repulsor` or `motor` for an engine of kjk.
        audio: BTreeMap<String, String> = BTreeMap::new(),
    }
}

record! {
    /// A simpler model of a part.
    pub struct LodRecord {
        /// The model.
        model: String,
        /// How far the camera has to be from the vehicle for this model, in metres.
        from_m: f32,
    }
}

record! {
    /// A place for another part on a part. The guns in the places of a turret turn with
    /// the turret, and the seat that fires the turret fires them too. No part in such a
    /// place works when the part below it is destroyed or switched off.
    pub struct OwnPlaceRecord {
        /// The place in lists.
        order: i32 = 0,
        /// Which kinds of parts fit, such as `weapon`.
        kinds: Vec<String>,
        /// The name of the place that the player reads. Without it the player reads the
        /// name in the record.
        name: Option<ShownText> = None,
        /// The largest part that fits, from 1 to 5.
        size: u8 = 1,
        /// Where the place is, in metres from the hardpoint of the part below it and along
        /// the axes of that hardpoint.
        at: [f32; 3] = [0.0; 3],
        /// Which way a part here looks, seen from the part below it: yaw, pitch and roll in
        /// degrees. All guns of a turret point where the turret points.
        turn_deg: [f32; 3] = [0.0; 3],
        /// Half the size of the box where a shot hits the part, in metres.
        half: Option<[f32; 3]> = None,
        /// Whether the part below needs a part here.
        required: bool = false,
    }
}

record! {
    /// What a part does when its key is pressed.
    pub struct ActiveRecord {
        /// The effect: `afterburner_burst` makes the vehicle faster,
        /// `shield_overcharge` charges its shields faster, `chaff` makes missiles
        /// lose it, `ecm` jams the missiles of the enemies in reach, `sensor_cloak` hides it from sensors, `tractor_beam` pulls
        /// another vehicle to a dock port of this one, and `tow_line` takes a wreck, an
        /// empty ship or an object in tow or lets it go. `hook` leaves the work to the
        /// function of a mod that the part names in `hook`.
        effect: String,
        /// The key: `boost`, `special`, `countermeasures` or `jump`.
        slot: String,
        /// How long the effect lasts.
        duration_ms: u32,
        /// How long the part has to rest after the effect. Together with
        /// `duration_ms` it can be 65535 at most.
        cooldown_ms: u32,
        /// How much hotter one use makes the part, in percent of what it can take.
        /// A part that would get hotter than 100 percent cannot be used.
        heat_cost: i32 = 0,
        /// How much power the part uses while the effect lasts.
        power_draw: i32 = 0,
        /// Only for `tractor_beam`, `tow_line` and `ecm`, which need it. How far away it takes
        /// hold of a vehicle or jams one, in metres. A beam counts from the dock port, a line
        /// from the hull, and a jammer from the middle of the vehicle.
        reach_m: Option<u16> = None,
        /// Only for `tractor_beam` and `tow_line`, which need it. How fast it pulls, in
        /// metres per second.
        pull_m_s: Option<u16> = None,
        /// Only for `tow_line`, which needs it. How much room the line leaves between the
        /// two vehicles, in metres.
        length_m: Option<u16> = None,
        /// Only for `tow_line`, which needs it. How much force the line can do, in
        /// kilonewtons. With 1,000 it speeds up 100 tonnes by 10 m/s in a second.
        strength_kn: Option<u32> = None,
    }
}

record! {
    /// How a gun fires. It fires along the direction of its hardpoint for as long
    /// as the button is held.
    pub struct GunRecord {
        /// The record of what it fires.
        shot: String,
        /// How long it takes from one shot to the next.
        interval_ms: u16,
        /// How far a shot can stray from where the gun points, in degrees. A guided missile
        /// never strays.
        spread_deg: f32 = 0.0,
    }
}

record! {
    /// The shield that a generator makes. A vehicle with several generators has
    /// the sum of their points.
    pub struct ShieldRecord {
        /// How much damage the shield takes on each side of the vehicle.
        points: i32,
        /// How many points each side gets back in a second.
        recharge_per_s: u32,
        /// How long a side has to be without a hit until it gets points back.
        recharge_after_ms: u16 = 4_000,
        /// The red, green and blue of its light where a shot hits it, from 0 to 1.
        color: [f32; 3] = [0.3, 0.6, 1.0],
    }
}

record! {
    /// What a gun fires.
    pub struct ShotRecord {
        /// How fast it is. The speed of the vehicle that fires comes on top.
        speed_m_s: f32,
        /// How long it flies.
        life_ms: u32,
        /// How thick it is, for what it hits. It is half of the width.
        radius_m: f32 = 0.05,
        /// How many points of damage it does.
        damage: u16,
        /// The record of the kind of damage. Without one the damage is the same
        /// for everything.
        damage_type: Option<String> = None,
        /// The record of how it follows a target. A shot with one is a guided
        /// missile. A shot without one flies straight on.
        guidance: Option<String> = None,
        /// The red, green and blue of its light, from 0 to 1.
        color: [f32; 3] = [1.0, 0.25, 0.1],
        /// How long it is drawn.
        length_m: f32 = 3.0,
        /// How wide it is drawn.
        width_m: f32 = 0.12,
        /// The sound of the gun: the name of a file of the game without its
        /// ending.
        sound: Option<String> = None,
        /// The sound where the shot hits something.
        hit_sound: Option<String> = None,
    }
}

choice! {
    /// How a missile turns towards its target.
    pub enum Pursuit {
        /// It always points at the target. It ends up behind a target that crosses
        /// its way.
        Pure = "pure",
        /// It points at the place where it meets the target when the target does
        /// not turn.
        Lead = "lead",
        /// It turns faster than the direction to the target turns. It needs the
        /// smallest turns to hit a target that turns away, as real missiles do.
        Proportional = "proportional",
    }
}

record! {
    /// How a missile is locked on a target, and how it follows the target.
    pub struct GuidanceRecord {
        /// How it turns towards the target.
        pursuit: Pursuit = Pursuit::Proportional,
        /// How many times as fast as the direction to the target the missile turns.
        /// Only `proportional` uses it. The usual numbers are from 3 to 5.
        gain: f32 = 4.0,
        /// How fast the missile turns at most.
        turn_deg_s: f32,
        /// How far from its nose the missile sees the target, in degrees. A missile
        /// that does not see its target any more flies straight on.
        seeker_deg: f32 = 60.0,
        /// How long the missile flies straight on after it left the launcher.
        straight_ms: u16 = 250,
        /// How long the target has to be in front of the launcher until the
        /// missile is locked on it. A missile that is fired before that flies
        /// straight on.
        lock_ms: u16 = 1_500,
        /// How far from the direction of the launcher the target can be for that,
        /// in degrees.
        lock_deg: f32 = 12.0,
        /// How far away the target can be for that.
        lock_m: f32 = 3_000.0,
        /// How likely the missile loses a target that uses chaff, in thousandths. It
        /// flies straight on after that.
        decoyed_thousandths: u16 = 700,
        /// How likely the missile loses its target when a jammer of the target's side starts
        /// close to the target, in thousandths.
        jammed_thousandths: u16 = 400,
        /// The function of a mod that says where the missile turns, such as `my_mod:swarm`. The
        /// mod names it in the list `guides` in its `mod.toml`. Then `pursuit` and `gain` count
        /// only when the function goes wrong.
        guide: Option<String> = None,
    }
}

record! {
    /// How much a kind of damage does to what it hits, in thousandths of the
    /// points of the shot.
    pub struct DamageTypeRecord {
        /// The name that the player reads.
        name: ShownText,
        /// To a shield. A shield that is not strong enough for the whole shot lets
        /// the rest of it through. A shot with 0 here never gets through a shield.
        shield_thousandths: u16 = 1_000,
        /// To each class of armour. This number and the next ones are multiplied.
        /// A shot with 0 for a class cannot damage the hull or the parts of such a
        /// vehicle.
        armour_thousandths: ArmourShares = ArmourShares {
            light: 1_000,
            medium: 1_000,
            heavy: 1_000,
            capital: 1_000,
        },
        /// To the hull of a vehicle.
        hull_thousandths: u16 = 1_000,
        /// To the part of a vehicle that is hit.
        part_thousandths: u16 = 1_000,
        /// To a character.
        crew_thousandths: u16 = 1_000,
        /// The row of `damagetypes.2da`, for the resistances and the immunities
        /// of a character.
        row: Option<u8> = None,
    }
}

record! {
    /// How much a kind of damage does to each class of armour, in thousandths.
    pub struct ArmourShares {
        /// To bikes, speeders and creatures.
        light: u16 = 1_000,
        /// To fighters, freighters and small ground vehicles.
        medium: u16 = 1_000,
        /// To tanks, large walkers and gunships.
        heavy: u16 = 1_000,
        /// To large warships and stations.
        capital: u16 = 1_000,
    }
}

impl ArmourShares {
    pub fn of(&self, class: ArmourClass) -> u16 {
        match class {
            ArmourClass::Light => self.light,
            ArmourClass::Medium => self.medium,
            ArmourClass::Heavy => self.heavy,
            ArmourClass::Capital => self.capital,
        }
    }
}

/// How a vehicle moves or how an AI pilot flies: the name of a model and the
/// numbers that this model asks for ([`crate::HandlingModel::keys`],
/// [`crate::PilotModel::keys`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRecord {
    pub model: String,
    pub numbers: BTreeMap<String, Value>,
}

impl FromRecord for ModelRecord {
    fn read(value: &Value, path: &str) -> Result<Self, FieldError> {
        let mut table = record_types::table(value, path)?.clone();
        let model = (table.remove("model")).ok_or_else(|| {
            FieldError::new(
                join(path, "model"),
                "the record needs this field. It names a model, such as `hover` for a handling record",
            )
        })?;
        Ok(Self {
            model: String::read(&model, &join(path, "model"))?,
            numbers: table.into_iter().collect(),
        })
    }

    fn shape() -> Shape {
        Shape::Open
    }
}
