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

/// The kinds of records that this crate reads, each with its schema.
pub fn schemas() -> [(&'static str, Shape); 6] {
    [
        (VEHICLE, VehicleRecord::shape()),
        (HANDLING, ModelRecord::shape()),
        (PART, PartRecord::shape()),
        (PILOT, ModelRecord::shape()),
        (SHOT, ShotRecord::shape()),
        (DAMAGE_TYPE, DamageTypeRecord::shape()),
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
        /// The boxes that make up the hull, for shots and for collisions.
        hull: Vec<HullBox> = Vec::new(),
        /// The handling record for each medium that the vehicle can move in.
        tuning: TuningRecord = TuningRecord { air: None, vacuum: None, water: None },
        /// How much damage the hull takes. A vehicle with 0 cannot be damaged.
        hull_points: i32 = 0,
        /// The seats, each under its own name.
        seats: BTreeMap<String, SeatRecord> = BTreeMap::new(),
        /// The places for parts, each under its own name.
        hardpoints: BTreeMap<String, HardpointRecord> = BTreeMap::new(),
        /// The part that a new vehicle has in each hardpoint.
        loadout: BTreeMap<String, String> = BTreeMap::new(),
        /// What happens to the vehicle when its pilot loses the connection.
        on_disconnect: DisconnectPolicy = DisconnectPolicy::Wait,
        /// How long the vehicle stays after that with the policy `despawn`.
        despawn_after_s: u32 = 0,
        /// The script that runs for each event of the vehicle.
        scripts: BTreeMap<String, String> = BTreeMap::new(),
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
        /// Steers something from a distance, as TSL's remote droid is.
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
        /// What the seat is for.
        kind: SeatKind,
        /// Where the character sits, in metres from the middle of the vehicle.
        at: [f32; 3],
        /// Which way the character looks, in degrees to the left of forward.
        facing_deg: f32 = 0.0,
        /// The animation of a character in the seat: the name of a row of
        /// `animations.2da`. A character whose model lacks it sits as on a chair.
        pose: Option<String> = None,
        /// What the character's hands and feet hold on to.
        ik: GripRecord = GripRecord { hands: Vec::new(), feet: Vec::new() },
        /// The animation of entering the seat.
        enter: Option<String> = None,
        /// The animation of leaving the seat.
        leave: Option<String> = None,
        /// Where a character stands after leaving, in metres from the middle of
        /// the vehicle. The first place that is not blocked is used. When all of
        /// them are blocked, places around the hull are tried too. In a ship
        /// with an inside the places are inside.
        exits: Vec<[f32; 3]> = Vec::new(),
        /// What the seat controls. The channels of the engine are `flight`,
        /// `turret`, `weapon`, `power` and `systems`. `weapon.0` stands for the
        /// guns whose hardpoints have the group 0. The first group in the list
        /// fires with the attack button, and the second one with the button of
        /// the other attack.
        channels: Vec<String> = Vec::new(),
        /// The camera of the player in the seat.
        camera: Option<String> = None,
        /// Whether shots can hit the character in the seat, who can also use a
        /// pistol there.
        open: bool = false,
        /// Only a member of this faction can enter.
        faction: Option<String> = None,
        /// Nobody can enter until a script unlocks the seat.
        locked: bool = false,
        /// A script that decides whether a character can enter.
        check: Option<String> = None,
    }
}

record! {
    /// What a character in a seat holds on to, as the names of nodes of the
    /// vehicle's model.
    pub struct GripRecord {
        /// For the left and the right hand.
        hands: Vec<String> = Vec::new(),
        /// For the left and the right foot.
        feet: Vec<String> = Vec::new(),
    }
}

record! {
    /// A place for a part.
    pub struct HardpointRecord {
        /// The place of the hardpoint in lists.
        order: i32 = 0,
        /// Which kinds of parts fit, such as `engine`, `booster` or `weapon`.
        kinds: Vec<String>,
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
        /// a dock port it is the size of the doorway.
        half: Option<[f32; 3]> = None,
        /// Which guns fire together. A seat with the channel `weapon.1` fires
        /// the guns of group 1.
        group: u8 = 0,
        /// Whether the vehicle needs a part here.
        required: bool = false,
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
        /// How much damage the part takes until it breaks.
        points: u16 = 100,
        /// How much power the part uses.
        power_draw: i32 = 0,
        /// How much power the part makes.
        power_output: i32 = 0,
        /// How much heat the part makes while it is on.
        heat_per_s: f32 = 0.0,
        /// How much the part changes the numbers of the vehicle. A name ends
        /// with `_mul` for a factor and has `_add_` before the unit for a sum.
        tuning_deltas: BTreeMap<String, f32> = BTreeMap::new(),
        /// What the part does when its key is pressed.
        active: Option<ActiveRecord> = None,
        /// How the part fires, when it is a gun.
        gun: Option<GunRecord> = None,
        /// The model that is drawn at the hardpoint.
        model: Option<String> = None,
        /// The model that is drawn when the first one is not installed.
        fallback_model: Option<String> = None,
        /// The effects of the part, by the moment they show at.
        vfx: BTreeMap<String, String> = BTreeMap::new(),
        /// The sounds of the part, by the moment they play at.
        audio: BTreeMap<String, String> = BTreeMap::new(),
    }
}

record! {
    /// What a part does when its key is pressed.
    pub struct ActiveRecord {
        /// The effect, such as `afterburner_burst`.
        effect: String,
        /// The key: `boost`, `special`, `countermeasures` or `jump`.
        slot: String,
        /// How long the effect lasts.
        duration_ms: u32,
        /// How long until the part can be used again.
        cooldown_ms: u32,
        /// How much heat one use makes.
        heat_cost: i32 = 0,
        /// How much power the part uses while the effect lasts.
        power_draw: i32 = 0,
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

record! {
    /// How much a kind of damage does to what it hits, in thousandths of the
    /// points of the shot.
    pub struct DamageTypeRecord {
        /// The name that the player reads.
        name: ShownText,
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
